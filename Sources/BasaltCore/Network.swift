import Darwin
import Foundation
import SystemConfiguration

final class NetworkSampler {
    private var lastIn: UInt64?
    private var lastOut: UInt64?
    private var sessionIn: UInt64 = 0
    private var sessionOut: UInt64 = 0
    private var info = Info()
    private var infoRefreshed = Date.distantPast

    private struct Info {
        var primary: String?
        var kind: String?
        var router: String?
        var dns: [String] = []
        var addresses: [String: (v4: String?, v6: String?, mac: String?)] = [:]
        var kinds: [String: String] = [:]
    }

    private struct Counter {
        let name: String
        let type: UInt8
        let up: Bool
        let bytesIn: UInt64
        let bytesOut: UInt64
    }

    func sample(interval: TimeInterval, now: Date) -> NetworkSnapshot {
        var snapshot = NetworkSnapshot()
        if now.timeIntervalSince(infoRefreshed) > 10 {
            info = Self.readInfo()
            infoRefreshed = now
        }

        let counters = Self.readCounters()
        var totalIn: UInt64 = 0
        var totalOut: UInt64 = 0
        for counter in counters where Self.isPhysical(counter) {
            totalIn &+= counter.bytesIn
            totalOut &+= counter.bytesOut
        }
        if let lastIn, let lastOut, interval > 0 {
            // A counter that goes backwards means an interface went away; skip that tick.
            let deltaIn = totalIn >= lastIn ? totalIn - lastIn : 0
            let deltaOut = totalOut >= lastOut ? totalOut - lastOut : 0
            snapshot.downRate = Double(deltaIn) / interval
            snapshot.upRate = Double(deltaOut) / interval
            sessionIn &+= deltaIn
            sessionOut &+= deltaOut
        }
        lastIn = totalIn
        lastOut = totalOut
        snapshot.sessionIn = sessionIn
        snapshot.sessionOut = sessionOut

        snapshot.primaryInterface = info.primary
        snapshot.primaryKind = info.kind
        snapshot.router = info.router
        snapshot.dns = info.dns
        snapshot.interfaces = counters.compactMap { counter in
            let address = info.addresses[counter.name]
            guard address?.v4 != nil || counter.name == info.primary else { return nil }
            guard !counter.name.hasPrefix("lo") else { return nil }
            return NetworkInterface(
                name: counter.name, ipv4: address?.v4, ipv6: address?.v6, mac: address?.mac,
                isUp: counter.up, bytesIn: counter.bytesIn, bytesOut: counter.bytesOut
            )
        }
        snapshot.vpnActive = snapshot.interfaces.contains {
            ($0.name.hasPrefix("utun") || $0.name.hasPrefix("ipsec") || $0.name.hasPrefix("ppp")) && $0.ipv4 != nil
        }
        return snapshot
    }

    /// Only real hardware links count toward throughput, so VPN tunnels and bridges aren't counted twice.
    private static func isPhysical(_ counter: Counter) -> Bool {
        let name = counter.name
        if name.hasPrefix("en") { return true }
        if name.hasPrefix("pdp_ip") { return true }
        return false
    }

    private static func readCounters() -> [Counter] {
        var mib: [Int32] = [CTL_NET, PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0]
        var length = 0
        guard sysctl(&mib, UInt32(mib.count), nil, &length, nil, 0) == 0, length > 0 else { return [] }
        var buffer = [UInt8](repeating: 0, count: length)
        guard sysctl(&mib, UInt32(mib.count), &buffer, &length, nil, 0) == 0 else { return [] }

        var result: [Counter] = []
        var offset = 0
        buffer.withUnsafeBytes { raw in
            while offset + MemoryLayout<if_msghdr>.size <= length {
                let header = raw.loadUnaligned(fromByteOffset: offset, as: if_msghdr.self)
                let messageLength = Int(header.ifm_msglen)
                guard messageLength > 0 else { break }
                if Int32(header.ifm_type) == RTM_IFINFO2, offset + MemoryLayout<if_msghdr2>.size <= length {
                    let message = raw.loadUnaligned(fromByteOffset: offset, as: if_msghdr2.self)
                    var nameBuffer = [CChar](repeating: 0, count: Int(IF_NAMESIZE) + 1)
                    if if_indextoname(UInt32(message.ifm_index), &nameBuffer) != nil {
                        result.append(Counter(
                            name: String(cBuffer: nameBuffer),
                            type: message.ifm_data.ifi_type,
                            up: (message.ifm_flags & IFF_UP) != 0 && (message.ifm_flags & IFF_RUNNING) != 0,
                            bytesIn: message.ifm_data.ifi_ibytes,
                            bytesOut: message.ifm_data.ifi_obytes
                        ))
                    }
                }
                offset += messageLength
            }
        }
        return result
    }

    private static func readInfo() -> Info {
        var info = Info()
        if let store = SCDynamicStoreCreate(nil, "Basalt" as CFString, nil, nil) {
            if let global = SCDynamicStoreCopyValue(store, "State:/Network/Global/IPv4" as CFString) as? [String: Any] {
                info.primary = global["PrimaryInterface"] as? String
                info.router = global["Router"] as? String
            }
            if let dns = SCDynamicStoreCopyValue(store, "State:/Network/Global/DNS" as CFString) as? [String: Any] {
                // Link-local servers carry an interface suffix (fe80::1%en0) that means nothing to a reader.
                info.dns = (dns["ServerAddresses"] as? [String] ?? []).map { String($0.split(separator: "%").first ?? Substring($0)) }
            }
        }
        if let interfaces = SCNetworkInterfaceCopyAll() as? [SCNetworkInterface] {
            for interface in interfaces {
                guard let bsd = SCNetworkInterfaceGetBSDName(interface) as String? else { continue }
                if let display = SCNetworkInterfaceGetLocalizedDisplayName(interface) as String? {
                    info.kinds[bsd] = display
                }
            }
        }
        if let primary = info.primary {
            info.kind = info.kinds[primary] ?? (primary.hasPrefix("utun") ? "VPN" : nil)
        }

        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0, let first = list else { return info }
        defer { freeifaddrs(list) }
        var cursor: UnsafeMutablePointer<ifaddrs>? = first
        while let entry = cursor {
            defer { cursor = entry.pointee.ifa_next }
            guard let address = entry.pointee.ifa_addr else { continue }
            let name = String(cString: entry.pointee.ifa_name)
            var record = info.addresses[name] ?? (nil, nil, nil)
            switch Int32(address.pointee.sa_family) {
            case AF_INET:
                record.v4 = Self.hostString(address, length: socklen_t(MemoryLayout<sockaddr_in>.size))
            case AF_INET6:
                if let text = Self.hostString(address, length: socklen_t(MemoryLayout<sockaddr_in6>.size)) {
                    let clean = text.split(separator: "%").first.map(String.init) ?? text
                    // Prefer a routable address over a link-local one.
                    if record.v6 == nil || (record.v6?.hasPrefix("fe80") == true && !clean.hasPrefix("fe80")) {
                        record.v6 = clean
                    }
                }
            case AF_LINK:
                address.withMemoryRebound(to: sockaddr_dl.self, capacity: 1) { link in
                    guard link.pointee.sdl_alen == 6 else { return }
                    let nameLength = Int(link.pointee.sdl_nlen)
                    let bytes = withUnsafePointer(to: &link.pointee.sdl_data) { pointer in
                        pointer.withMemoryRebound(to: UInt8.self, capacity: nameLength + 6) { data in
                            (0..<6).map { data[nameLength + $0] }
                        }
                    }
                    let mac = bytes.map { String(format: "%02x", $0) }.joined(separator: ":")
                    // macOS hands out this placeholder when it withholds the real address.
                    if mac != "02:00:00:00:00:00" { record.mac = mac }
                }
            default:
                break
            }
            info.addresses[name] = record
        }
        return info
    }

    private static func hostString(_ address: UnsafePointer<sockaddr>, length: socklen_t) -> String? {
        var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
        guard getnameinfo(address, length, &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0 else { return nil }
        return String(cBuffer: host)
    }
}

/// Attributes traffic to processes using `nettop`, the only unprivileged source macOS offers.
///
/// Each poll is a short one-shot run, so there is never a helper process left behind.
final class NetTopMonitor {
    private var totals: [pid_t: (bytesIn: Double, bytesOut: Double)] = [:]
    private var polled: Date?
    private var rates: [pid_t: (down: Double, up: Double)] = [:]

    /// Returns the latest per-process rates, refreshing them at most every few seconds.
    func poll(now: Date, minimumInterval: TimeInterval = 2.5) -> [pid_t: (down: Double, up: Double)] {
        if let polled, now.timeIntervalSince(polled) < minimumInterval { return rates }
        let rows = Self.run()
        guard !rows.isEmpty else { return rates }
        var next: [pid_t: (bytesIn: Double, bytesOut: Double)] = [:]
        next.reserveCapacity(rows.count)
        for row in rows {
            let existing = next[row.pid] ?? (0, 0)
            next[row.pid] = (existing.bytesIn + row.bytesIn, existing.bytesOut + row.bytesOut)
        }
        if let polled {
            let elapsed = now.timeIntervalSince(polled)
            var updated: [pid_t: (down: Double, up: Double)] = [:]
            if elapsed > 0, elapsed < 60 {
                for (pid, current) in next {
                    guard let previous = totals[pid] else { continue }
                    let down = max(0, current.bytesIn - previous.bytesIn) / elapsed
                    let up = max(0, current.bytesOut - previous.bytesOut) / elapsed
                    if down > 0 || up > 0 { updated[pid] = (down, up) }
                }
            }
            rates = updated
        }
        totals = next
        polled = now
        return rates
    }

    func reset() {
        totals = [:]
        rates = [:]
        polled = nil
    }

    private static func run() -> [(pid: pid_t, bytesIn: Double, bytesOut: Double)] {
        // -n skips reverse DNS, which is what makes a one-shot sample return instantly.
        // -t external leaves out loopback, so an app talking to itself on localhost is not
        // counted as traffic the headline figure (which reads the real interfaces) never sees.
        guard let data = Tool.run("/usr/bin/nettop", ["-P", "-L", "1", "-x", "-n", "-t", "external", "-J", "bytes_in,bytes_out"]),
              let text = String(data: data, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { parse(line: String($0)) }
    }

    /// Parses one `name.pid,bytes_in,bytes_out,` row.
    static func parse(line: String) -> (pid: pid_t, bytesIn: Double, bytesOut: Double)? {
        let fields = line.split(separator: ",", omittingEmptySubsequences: false)
        guard fields.count >= 3,
              let dot = fields[0].lastIndex(of: "."),
              let pid = pid_t(fields[0][fields[0].index(after: dot)...]),
              let bytesIn = Double(fields[1]),
              let bytesOut = Double(fields[2])
        else { return nil }
        return (pid, bytesIn, bytesOut)
    }
}
