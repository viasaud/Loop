import Darwin
import Foundation
import Security

public struct SigningInfo: Sendable, Equatable {
    public var identifier: String?
    public var teamID: String?
    public var authority: String?
    public var isSandboxed: Bool = false
    public var hardenedRuntime: Bool = false
    public var isApple: Bool = false
    public var isSigned: Bool = false
    public var entitlementCount: Int = 0

    public var summary: String {
        guard isSigned else { return "Unsigned" }
        if isApple { return "Apple" }
        if let authority { return authority }
        return teamID.map { "Team \($0)" } ?? "Ad-hoc signed"
    }
}

/// The deep, on-demand view of one process. Its environment variables are never decoded or kept.
public struct ProcessDetails: Sendable, Equatable {
    public var pid: pid_t
    public var arguments: [String] = []
    public var workingDirectory: String?
    public var threads: Int?
    public var openFiles: [String] = []
    public var ports: [Int] = []
    public var signing: SigningInfo?
    public var userTime: Double = 0
    public var systemTime: Double = 0
    public var pageIns: UInt64 = 0
    public var architecture: String = ""
    public var accessible: Bool = false
}

public enum ProcessInspector {
    public static func inspect(pid: pid_t, translated: Bool) -> ProcessDetails {
        var details = ProcessDetails(pid: pid)
        details.arguments = ProcKit.arguments(pid)
        details.workingDirectory = ProcKit.workingDirectory(pid)
        details.threads = ProcKit.threadCount(pid)
        details.openFiles = ProcKit.openFiles(pid)
        details.ports = Array(Set(ProcKit.listeningSockets(pid).map(\.port))).sorted()
        details.signing = signing(pid: pid)
        if let usage = ProcKit.rusage(pid) {
            details.accessible = true
            details.userTime = Double(usage.ri_user_time) * ProcKit.timebase / 1_000_000_000
            details.systemTime = Double(usage.ri_system_time) * ProcKit.timebase / 1_000_000_000
            details.pageIns = usage.ri_pageins
        }
        #if arch(arm64)
        details.architecture = translated ? "Intel (Rosetta)" : "Apple silicon"
        #else
        details.architecture = "Intel"
        #endif
        return details
    }

    public static func signing(pid: pid_t) -> SigningInfo? {
        var code: SecCode?
        let attributes = [kSecGuestAttributePid: pid] as CFDictionary
        guard SecCodeCopyGuestWithAttributes(nil, attributes, [], &code) == errSecSuccess, let code else { return nil }
        var staticCode: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess, let staticCode else { return nil }
        var raw: CFDictionary?
        let flags = SecCSFlags(rawValue: kSecCSSigningInformation | kSecCSRequirementInformation)
        guard SecCodeCopySigningInformation(staticCode, flags, &raw) == errSecSuccess,
              let info = raw as? [String: Any]
        else { return nil }

        var result = SigningInfo()
        result.identifier = info[kSecCodeInfoIdentifier as String] as? String
        result.teamID = info[kSecCodeInfoTeamIdentifier as String] as? String
        result.isSigned = result.identifier != nil
        if let codeFlags = (info[kSecCodeInfoFlags as String] as? NSNumber)?.uint32Value {
            result.hardenedRuntime = (codeFlags & 0x10000) != 0
        }
        if let entitlements = info[kSecCodeInfoEntitlementsDict as String] as? [String: Any] {
            result.entitlementCount = entitlements.count
            result.isSandboxed = (entitlements["com.apple.security.app-sandbox"] as? Bool) ?? false
        }
        if let certificates = info[kSecCodeInfoCertificates as String] as? [SecCertificate], let leaf = certificates.first {
            let summary = SecCertificateCopySubjectSummary(leaf) as String?
            result.authority = summary
            result.isApple = summary == "Software Signing" || summary == "Apple Mac OS Application Signing"
        }
        if result.identifier?.hasPrefix("com.apple.") == true, result.teamID == nil, result.authority == "Software Signing" {
            result.isApple = true
        }
        return result
    }
}

/// Signals Basalt can send. Every caller asks the person first.
public enum ProcessAction: Sendable {
    case terminate, kill, suspend, resume

    var signal: Int32 {
        switch self {
        case .terminate: return SIGTERM
        case .kill: return SIGKILL
        case .suspend: return SIGSTOP
        case .resume: return SIGCONT
        }
    }

    /// True while `pid` is still the process that started at `startTime`. A number can be
    /// handed to a new process once the old one exits.
    public static func isStillRunning(pid: pid_t, startTime: Date) -> Bool {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else {
            // Not ours to look at: it exists if a null signal reaches it or is refused.
            return Darwin.kill(pid, 0) == 0 || errno == EPERM
        }
        let start = Double(info.pbi_start_tvsec) + Double(info.pbi_start_tvusec) / 1_000_000
        return abs(start - startTime.timeIntervalSince1970) < 0.01
    }

    /// Sends the signal. Returns false when macOS refuses, typically for processes owned by another user.
    @discardableResult
    public func send(to pid: pid_t) -> Bool {
        guard pid > 1, pid != getpid() else { return false }
        return Darwin.kill(pid, signal) == 0
    }
}
