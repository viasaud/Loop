import Darwin
import Foundation

@_silgen_name("responsibility_get_pid_responsible_for_pid")
private func responsibility_get_pid_responsible_for_pid(_ pid: pid_t) -> pid_t

/// Low-level process queries shared by the sampler, the inspector and the developer tools.
enum ProcKit {
    static let timebase: Double = {
        var info = mach_timebase_info_data_t()
        mach_timebase_info(&info)
        return Double(info.numer) / Double(info.denom)
    }()

    /// Every process, or nil if the kernel would not say. Processes that appear between the
    /// two calls can overflow the buffer (a build forking by the hundred), so it is tried
    /// again with more room rather than reported as a Mac with nothing running.
    static func listAll() -> [kinfo_proc]? {
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_ALL]
        var headroom = 64
        for _ in 0..<4 {
            var size = 0
            guard sysctl(&mib, UInt32(mib.count), nil, &size, nil, 0) == 0, size > 0 else { return nil }
            let capacity = size / MemoryLayout<kinfo_proc>.stride + headroom
            var list = [kinfo_proc](repeating: kinfo_proc(), count: capacity)
            size = capacity * MemoryLayout<kinfo_proc>.stride
            if sysctl(&mib, UInt32(mib.count), &list, &size, nil, 0) == 0 {
                return Array(list.prefix(size / MemoryLayout<kinfo_proc>.stride))
            }
            guard errno == ENOMEM else { return nil }
            headroom *= 4
        }
        return nil
    }

    static func path(_ pid: pid_t) -> String {
        var buffer = [UInt8](repeating: 0, count: Int(MAXPATHLEN) * 4)
        let length = proc_pidpath(pid, &buffer, UInt32(buffer.count))
        return length > 0 ? String(decoding: buffer.prefix(Int(length)), as: UTF8.self) : ""
    }

    static func commandName(_ info: kinfo_proc) -> String {
        withUnsafePointer(to: info.kp_proc.p_comm) { pointer in
            pointer.withMemoryRebound(to: CChar.self, capacity: Int(MAXCOMLEN) + 1) { String(cString: $0) }
        }
    }

    static func rusage(_ pid: pid_t) -> rusage_info_v6? {
        var usage = rusage_info_v6()
        let result = withUnsafeMutablePointer(to: &usage) {
            $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) }
        }
        return result == 0 ? usage : nil
    }

    static func responsible(_ pid: pid_t) -> pid_t {
        let result = responsibility_get_pid_responsible_for_pid(pid)
        return result > 0 ? result : pid
    }

    static func workingDirectory(_ pid: pid_t) -> String? {
        var info = proc_vnodepathinfo()
        let size = Int32(MemoryLayout<proc_vnodepathinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, &info, size) == size else { return nil }
        let path = withUnsafePointer(to: info.pvi_cdir.vip_path) { pointer in
            pointer.withMemoryRebound(to: CChar.self, capacity: Int(MAXPATHLEN)) { String(cString: $0) }
        }
        return path.isEmpty ? nil : path
    }

    static func threadCount(_ pid: pid_t) -> Int? {
        var info = proc_taskinfo()
        let size = Int32(MemoryLayout<proc_taskinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTASKINFO, 0, &info, size) == size else { return nil }
        return Int(info.pti_threadnum)
    }

    /// A process's arguments. macOS hands back the arguments and the environment in one block;
    /// only the arguments are decoded, and the rest is discarded with the buffer.
    static func arguments(_ pid: pid_t) -> [String] {
        var mib: [Int32] = [CTL_KERN, KERN_PROCARGS2, pid]
        var size = 0
        guard sysctl(&mib, 3, nil, &size, nil, 0) == 0, size > MemoryLayout<Int32>.size else { return [] }
        var buffer = [UInt8](repeating: 0, count: size)
        guard sysctl(&mib, 3, &buffer, &size, nil, 0) == 0, size > MemoryLayout<Int32>.size else { return [] }
        let argc = buffer.withUnsafeBytes { $0.loadUnaligned(as: Int32.self) }
        var index = MemoryLayout<Int32>.size
        // Skip the executable path and the NUL padding that follows it.
        while index < size, buffer[index] != 0 { index += 1 }
        while index < size, buffer[index] == 0 { index += 1 }
        var arguments: [String] = []
        while index < size, arguments.count < Int(argc) {
            let start = index
            while index < size, buffer[index] != 0 { index += 1 }
            arguments.append(String(decoding: buffer[start..<index], as: UTF8.self))
            index += 1
        }
        return arguments
    }

    static func fileDescriptors(_ pid: pid_t) -> [proc_fdinfo] {
        let size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, nil, 0)
        guard size > 0 else { return [] }
        let stride = MemoryLayout<proc_fdinfo>.stride
        var list = [proc_fdinfo](repeating: proc_fdinfo(), count: Int(size) / stride + 8)
        let used = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, &list, Int32(list.count * stride))
        guard used > 0 else { return [] }
        return Array(list.prefix(Int(used) / stride))
    }

    /// TCP sockets this process is listening on.
    static func listeningSockets(_ pid: pid_t) -> [(port: Int, localOnly: Bool, ipv6: Bool)] {
        var result: [(Int, Bool, Bool)] = []
        for descriptor in fileDescriptors(pid) where descriptor.proc_fdtype == UInt32(PROX_FDTYPE_SOCKET) {
            var info = socket_fdinfo()
            let size = Int32(MemoryLayout<socket_fdinfo>.size)
            guard proc_pidfdinfo(pid, descriptor.proc_fd, PROC_PIDFDSOCKETINFO, &info, size) == size else { continue }
            guard info.psi.soi_kind == Int32(SOCKINFO_TCP) else { continue }
            let tcp = info.psi.soi_proto.pri_tcp
            guard tcp.tcpsi_state == TSI_S_LISTEN else { continue }
            let port = Int(UInt16(truncatingIfNeeded: tcp.tcpsi_ini.insi_lport).bigEndian)
            guard port > 0 else { continue }
            let isV6 = (tcp.tcpsi_ini.insi_vflag & UInt8(INI_IPV6)) != 0 && (tcp.tcpsi_ini.insi_vflag & UInt8(INI_IPV4)) == 0
            let localOnly: Bool
            if isV6 {
                let address = tcp.tcpsi_ini.insi_laddr.ina_6
                localOnly = isLoopback(ipv6: withUnsafeBytes(of: address) { Array($0) })
            } else {
                localOnly = isLoopback(ipv4: tcp.tcpsi_ini.insi_laddr.ina_46.i46a_addr4.s_addr)
            }
            result.append((port, localOnly, isV6))
        }
        return result
    }

    /// True for an address only this Mac can reach: anything in 127.0.0.0/8. The address is in
    /// network byte order, as the kernel stores it, so its first byte is the low one here.
    static func isLoopback(ipv4 address: UInt32) -> Bool {
        (address & 0xff) == 127
    }

    /// True for `::1`, and for an IPv4 loopback address written as IPv6 (`::ffff:127.x.x.x`).
    static func isLoopback(ipv6 bytes: [UInt8]) -> Bool {
        guard bytes.count == 16 else { return false }
        if bytes.dropLast().allSatisfy({ $0 == 0 }) && bytes[15] == 1 { return true }
        return bytes.prefix(10).allSatisfy { $0 == 0 } && bytes[10] == 0xff && bytes[11] == 0xff && bytes[12] == 127
    }

    static func openFiles(_ pid: pid_t, limit: Int = 400) -> [String] {
        var files: [String] = []
        for descriptor in fileDescriptors(pid) where descriptor.proc_fdtype == UInt32(PROX_FDTYPE_VNODE) {
            var info = vnode_fdinfowithpath()
            let size = Int32(MemoryLayout<vnode_fdinfowithpath>.size)
            guard proc_pidfdinfo(pid, descriptor.proc_fd, PROC_PIDFDVNODEPATHINFO, &info, size) == size else { continue }
            let path = withUnsafePointer(to: info.pvip.vip_path) { pointer in
                pointer.withMemoryRebound(to: CChar.self, capacity: Int(MAXPATHLEN)) { String(cString: $0) }
            }
            guard !path.isEmpty, path != "/dev/null" else { continue }
            files.append(path)
            if files.count >= limit { break }
        }
        return files
    }

    private static let userLock = NSLock()
    /// Only ever touched with `userLock` held.
    private nonisolated(unsafe) static var userNames: [uid_t: String] = [:]

    static func userName(_ uid: uid_t) -> String {
        userLock.lock()
        defer { userLock.unlock() }
        if let name = userNames[uid] { return name }
        let name: String
        if let entry = getpwuid(uid), let raw = entry.pointee.pw_name {
            name = String(cString: raw)
        } else {
            name = String(uid)
        }
        userNames[uid] = name
        return name
    }

    /// The outermost `.app` bundle that contains an executable, if any.
    static func bundlePath(for executable: String) -> String? {
        guard let range = executable.range(of: ".app/") else { return nil }
        return String(executable[..<range.lowerBound]) + ".app"
    }

    /// The name to show for an executable. Tools installed as `…/claude/versions/2.1.332` are
    /// named after the tool, not the version number that happens to be the file name.
    static func displayName(forPath path: String) -> String {
        let base = (path as NSString).lastPathComponent
        func looksLikeVersion(_ text: String) -> Bool {
            text.first?.isNumber == true && text.allSatisfy { $0.isNumber || $0 == "." }
        }
        // Helpers named by bundle identifier ("com.apple.quicklook.ThumbnailsAgent") read better by
        // their last part.
        let parts = base.split(separator: ".")
        if parts.count >= 3, ["com", "org", "net", "io", "app", "dev"].contains(parts[0].lowercased()),
           let last = parts.last, last.first?.isLetter == true, last.count > 2 {
            return String(last)
        }
        guard looksLikeVersion(base) else { return base }
        var directory = (path as NSString).deletingLastPathComponent
        for _ in 0..<5 {
            let name = (directory as NSString).lastPathComponent
            if name.isEmpty || name == "/" { break }
            if !looksLikeVersion(name), !["versions", "bin", "releases"].contains(name.lowercased()) { return name }
            directory = (directory as NSString).deletingLastPathComponent
        }
        return base
    }

    static func isSystemPath(_ path: String) -> Bool {
        if path.isEmpty { return true }
        // Apple's own apps live under /System too, but they are apps a person launches.
        if path.hasPrefix("/System/Applications/") { return false }
        if path.hasPrefix("/System/Volumes/Preboot/Cryptexes/App/") { return false }
        if path.hasPrefix("/System/Library/CoreServices/Finder.app/") { return false }
        for prefix in ["/System/", "/usr/libexec/", "/usr/sbin/", "/sbin/", "/Library/Apple/", "/usr/bin/"] {
            if path.hasPrefix(prefix) { return true }
        }
        return false
    }
}

final class ProcessSampler {
    private struct Static {
        let start: Date
        let name: String
        let path: String
        let responsible: pid_t
        let user: String
        let isSystem: Bool
    }

    private struct Counters {
        var cpuTime: Double
        var diskRead: UInt64
        var diskWritten: UInt64
        var energy: UInt64
        var wakeups: UInt64
    }

    private struct Restricted {
        var cpuTime: Double
        var memory: UInt64
        var cpu: Double
    }

    private var statics: [pid_t: Static] = [:]
    private var counters: [pid_t: Counters] = [:]
    private var restricted: [pid_t: Restricted] = [:]
    private var restrictedRefreshed = Date.distantPast
    var restrictedInterval: TimeInterval = 3.5
    private let myUID = getuid()

    /// Nil when the process list could not be read: the caller keeps what it had.
    func sample(interval: TimeInterval, now: Date, network: [pid_t: (down: Double, up: Double)]) -> ProcessSnapshot? {
        guard let list = ProcKit.listAll() else { return nil }
        refreshRestricted(now: now)

        var samples: [ProcessSample] = []
        samples.reserveCapacity(list.count)
        var seen = Set<pid_t>()
        seen.reserveCapacity(list.count)
        var nextCounters: [pid_t: Counters] = [:]
        nextCounters.reserveCapacity(list.count)

        for info in list {
            let pid = info.kp_proc.p_pid
            guard pid >= 0, !seen.contains(pid) else { continue }
            seen.insert(pid)
            let start = Date(timeIntervalSince1970: Double(info.kp_proc.p_starttime.tv_sec) + Double(info.kp_proc.p_starttime.tv_usec) / 1_000_000)
            let uid = info.kp_eproc.e_ucred.cr_uid

            let fixed: Static
            if let known = statics[pid], abs(known.start.timeIntervalSince(start)) < 0.001 {
                fixed = known
            } else {
                let path = ProcKit.path(pid)
                let command = ProcKit.commandName(info)
                let name = pid == 0 ? "kernel_task" : (path.isEmpty ? command : ProcKit.displayName(forPath: path))
                fixed = Static(
                    start: start,
                    name: name,
                    path: path,
                    responsible: ProcKit.responsible(pid),
                    user: ProcKit.userName(uid),
                    isSystem: ProcKit.isSystemPath(path) || (uid != myUID && uid < 500)
                )
                statics[pid] = fixed
            }

            var sample = ProcessSample(
                pid: pid, ppid: info.kp_eproc.e_ppid, responsiblePid: fixed.responsible, uid: uid, user: fixed.user,
                name: fixed.name, path: fixed.path, startTime: start,
                cpu: 0, memory: 0, cpuTime: 0, diskReadRate: 0, diskWriteRate: 0, diskRead: 0, diskWritten: 0,
                power: 0, wakeups: 0, netInRate: 0, netOutRate: 0, peakMemory: 0,
                isSuspended: info.kp_proc.p_stat == SSTOP,
                isTranslated: (info.kp_proc.p_flag & P_TRANSLATED) != 0,
                isRestricted: false, isSystem: fixed.isSystem
            )

            if let usage = ProcKit.rusage(pid) {
                let cpuTime = Double(usage.ri_user_time + usage.ri_system_time) * ProcKit.timebase / 1_000_000_000
                let current = Counters(
                    cpuTime: cpuTime,
                    diskRead: usage.ri_diskio_bytesread,
                    diskWritten: usage.ri_diskio_byteswritten,
                    energy: usage.ri_energy_nj,
                    wakeups: usage.ri_pkg_idle_wkups + usage.ri_interrupt_wkups
                )
                nextCounters[pid] = current
                sample.cpuTime = cpuTime
                sample.memory = usage.ri_phys_footprint
                sample.peakMemory = usage.ri_lifetime_max_phys_footprint
                sample.diskRead = usage.ri_diskio_bytesread
                sample.diskWritten = usage.ri_diskio_byteswritten
                if let previous = counters[pid], interval > 0, current.cpuTime >= previous.cpuTime {
                    sample.cpu = (current.cpuTime - previous.cpuTime) / interval * 100
                    sample.diskReadRate = Double(current.diskRead &- previous.diskRead) / interval
                    sample.diskWriteRate = Double(current.diskWritten &- previous.diskWritten) / interval
                    if current.energy >= previous.energy {
                        sample.power = Double(current.energy - previous.energy) / 1_000_000_000 / interval
                    }
                    if current.wakeups >= previous.wakeups {
                        sample.wakeups = Double(current.wakeups - previous.wakeups) / interval
                    }
                }
            } else {
                sample.isRestricted = true
                if let fallback = restricted[pid] {
                    sample.cpu = fallback.cpu
                    sample.memory = fallback.memory
                    sample.cpuTime = fallback.cpuTime
                }
            }

            if let rates = network[pid] {
                sample.netInRate = rates.down
                sample.netOutRate = rates.up
            }
            samples.append(sample)
        }

        counters = nextCounters
        if statics.count > seen.count + 256 {
            statics = statics.filter { seen.contains($0.key) }
        }

        var snapshot = ProcessSnapshot()
        snapshot.processes = samples
        snapshot.apps = Self.group(samples)
        return snapshot
    }

    // MARK: Restricted processes

    /// The kernel only shares detailed accounting for our own processes. `ps` is setuid root, so its
    /// output fills in CPU time and memory for everything else without Basalt needing a privileged helper.
    private func refreshRestricted(now: Date) {
        let elapsed = now.timeIntervalSince(restrictedRefreshed)
        guard elapsed >= restrictedInterval else { return }
        let rows = Self.runPS()
        guard !rows.isEmpty else { return }
        var next: [pid_t: Restricted] = [:]
        next.reserveCapacity(rows.count)
        for row in rows {
            var cpu = 0.0
            if let previous = restricted[row.pid], elapsed < 60, row.cpuTime >= previous.cpuTime {
                cpu = (row.cpuTime - previous.cpuTime) / elapsed * 100
            }
            next[row.pid] = Restricted(cpuTime: row.cpuTime, memory: row.memory, cpu: cpu)
        }
        restricted = next
        restrictedRefreshed = now
    }

    private static func runPS() -> [(pid: pid_t, cpuTime: Double, memory: UInt64)] {
        guard let data = Tool.run("/bin/ps", ["-axo", "pid=,time=,rss="]),
              let text = String(data: data, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { parsePS(line: $0) }
    }

    static func parsePS(line: Substring) -> (pid: pid_t, cpuTime: Double, memory: UInt64)? {
        let fields = line.split(separator: " ", omittingEmptySubsequences: true)
        guard fields.count >= 3, let pid = pid_t(fields[0]), let rss = UInt64(fields[2]),
              let time = parseCPUTime(fields[1])
        else { return nil }
        return (pid, time, rss * 1024)
    }

    /// Parses `ps` cumulative CPU time: `MM:SS.ss`, `HH:MM:SS.ss` or `D-HH:MM:SS.ss`.
    static func parseCPUTime(_ text: Substring) -> Double? {
        var days = 0.0
        var rest = text
        if let dash = text.firstIndex(of: "-") {
            guard let d = Double(text[..<dash]) else { return nil }
            days = d
            rest = text[text.index(after: dash)...]
        }
        let parts = rest.split(separator: ":")
        guard !parts.isEmpty, parts.count <= 3 else { return nil }
        var seconds = 0.0
        for part in parts {
            guard let value = Double(part) else { return nil }
            seconds = seconds * 60 + value
        }
        return days * 86400 + seconds
    }

    // MARK: Grouping

    /// Rolls helper processes up into the app that is responsible for them.
    static func group(_ processes: [ProcessSample]) -> [AppGroup] {
        var byPid: [pid_t: ProcessSample] = [:]
        byPid.reserveCapacity(processes.count)
        for process in processes { byPid[process.pid] = process }

        var groups: [String: AppGroup] = [:]
        var order: [String] = []
        for process in processes {
            let leader = byPid[process.responsiblePid] ?? process
            let bundle = ProcKit.bundlePath(for: leader.path)
            let key = bundle ?? (leader.path.isEmpty ? "pid:\(leader.pid)" : leader.path)

            if groups[key] == nil {
                let name: String
                if let bundle {
                    name = ((bundle as NSString).lastPathComponent as NSString).deletingPathExtension
                } else {
                    name = leader.name
                }
                groups[key] = AppGroup(
                    id: key, name: name, bundlePath: bundle, leaderPid: leader.pid, pids: [],
                    cpu: 0, memory: 0, power: 0, diskRate: 0, netInRate: 0, netOutRate: 0,
                    isSystem: leader.isSystem, isSuspended: false, startTime: leader.startTime, measuredCount: 0
                )
                order.append(key)
            }
            groups[key]?.pids.append(process.pid)
            // Suspended as soon as any of its processes is: that is what Resume has to undo.
            if process.isSuspended { groups[key]?.isSuspended = true }
            if !process.isRestricted { groups[key]?.measuredCount += 1 }
            groups[key]?.cpu += process.cpu
            groups[key]?.memory += process.memory
            groups[key]?.power += process.power
            groups[key]?.diskRate += process.diskReadRate + process.diskWriteRate
            groups[key]?.netInRate += process.netInRate
            groups[key]?.netOutRate += process.netOutRate
            if process.startTime < (groups[key]?.startTime ?? .distantFuture), process.pid == leader.pid {
                groups[key]?.startTime = process.startTime
            }
        }
        return order.compactMap { groups[$0] }
    }
}
