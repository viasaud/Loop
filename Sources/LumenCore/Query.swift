import Foundation

/// What a filter is tested against: either one process or a whole app.
public struct QuerySubject: Sendable {
    public var name: String
    public var path: String
    public var cpu: Double
    public var memory: UInt64
    public var power: Double
    public var network: Double
    public var disk: Double
    public var pids: [pid_t]
    public var users: [String]
    public var isSuspended: Bool
    public var isSystem: Bool
    public var isApp: Bool
    public var ports: [Int]
    /// True when macOS will not share this subject's power and disk figures.
    public var isRestricted = false

    public init(name: String, path: String, cpu: Double, memory: UInt64, power: Double, network: Double, disk: Double,
                pids: [pid_t], users: [String], isSuspended: Bool, isSystem: Bool, isApp: Bool, ports: [Int]) {
        self.name = name
        self.path = path
        self.cpu = cpu
        self.memory = memory
        self.power = power
        self.network = network
        self.disk = disk
        self.pids = pids
        self.users = users
        self.isSuspended = isSuspended
        self.isSystem = isSystem
        self.isApp = isApp
        self.ports = ports
    }
}

/// A search-field filter such as `chrome cpu>10 mem>1GB`, `port:3000`, `is:suspended` or `/helper|agent/`.
public struct ProcessQuery: Sendable {
    enum Field: String { case cpu, memory, power, network, disk }
    enum Comparison { case greater, less, greaterOrEqual, lessOrEqual }

    enum Term: Sendable {
        case text(String)
        case regex(NSRegularExpression)
        case compare(Field, Comparison, Double)
        case pid(pid_t)
        case user(String)
        case port(Int)
        case flag(String, negated: Bool)
    }

    let terms: [Term]
    /// Words that look like a filter but could not be read, such as `mem>1gig` or `is:suspend`.
    /// They are left out of the match and reported, so a typo never reads as "everything matches".
    public let unrecognised: [String]

    public var isEmpty: Bool { terms.isEmpty }

    static let flags: Set<String> = ["suspended", "paused", "system", "macos", "app", "background"]

    /// True when the filter names one process outright: by number, port or owner.
    public var targetsMembers: Bool {
        terms.contains {
            switch $0 {
            case .pid, .port, .user: return true
            default: return false
            }
        }
    }

    /// "cpu > 10" and "mem>1 GB" mean what they would without the spaces, so the spaces go.
    static func normalise(_ text: String) -> String {
        var result = text
        let fields = "cpu|mem|memory|ram|power|energy|net|network|disk|io"
        let rules: [(String, String)] = [
            ("(?i)\\b(\(fields))\\s*(>=|<=|>|<)\\s*", "$1$2"),
            ("(?i)((?:>|<|=)[0-9.]+)\\s+(%|[kmgt]b?(?:/s)?|mw|w)(?=\\s|$)", "$1$2"),
            ("(?i)\\b(is|not|pid|port|user|name):\\s+", "$1:"),
        ]
        for (pattern, template) in rules {
            result = result.replacingOccurrences(of: pattern, with: template, options: .regularExpression)
        }
        return result
    }

    public init(_ text: String) {
        var parsed: [Term] = []
        var unread: [String] = []
        for token in Self.tokenize(Self.normalise(text)) {
            if let term = Self.parse(token) {
                parsed.append(term)
            } else {
                unread.append(token)
            }
        }
        terms = parsed
        unrecognised = unread
    }

    /// The filter's words as the filter reads them, for editing one of them in place.
    public static func words(_ text: String) -> [String] { tokenize(normalise(text)) }

    /// Splits on spaces, keeping `/regular expressions/` and "quoted phrases" whole.
    static func tokenize(_ text: String) -> [String] {
        var tokens: [String] = []
        var current = ""
        var delimiter: Character?
        for character in text {
            if let open = delimiter {
                current.append(character)
                if character == open {
                    delimiter = nil
                }
            } else if character == "/" && current.isEmpty || character == "\"" && current.isEmpty {
                delimiter = character
                current.append(character)
            } else if character == " " {
                if !current.isEmpty { tokens.append(current) }
                current = ""
            } else {
                current.append(character)
            }
        }
        if !current.isEmpty { tokens.append(current) }
        return tokens
    }

    static func parse(_ token: String) -> Term? {
        if token.count >= 2, token.hasPrefix("/"), token.hasSuffix("/") {
            let pattern = String(token.dropFirst().dropLast())
            if pattern.isEmpty { return nil }
            if let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) {
                return .regex(regex)
            }
            return .text(pattern.lowercased())
        }
        // A phrase still being typed, with its closing quote yet to come, is the phrase so far.
        if token.count >= 2, token.hasPrefix("\""), !token.dropFirst().contains("\"") {
            return .text(String(token.dropFirst()).lowercased())
        }
        if token.count >= 2, token.hasPrefix("\""), token.hasSuffix("\"") {
            let phrase = String(token.dropFirst().dropLast()).lowercased()
            return phrase.isEmpty ? nil : .text(phrase)
        }

        for (symbol, comparison) in [(">", Comparison.greater), ("<", Comparison.less)] {
            guard let range = token.range(of: symbol) else { continue }
            let key = token[..<range.lowerBound].lowercased()
            var valueText = String(token[range.upperBound...])
            var comparison = comparison
            if valueText.hasPrefix("=") {
                valueText.removeFirst()
                comparison = comparison == .greater ? .greaterOrEqual : .lessOrEqual
            }
            guard let field = field(named: key) else { break }
            let value: Double?
            switch field {
            case .cpu:
                value = Double(valueText.replacingOccurrences(of: "%", with: ""))
            case .power:
                value = parsePower(valueText)
            case .memory, .network, .disk:
                value = parseSize(valueText)
            }
            guard let value else { return nil }
            return .compare(field, comparison, value)
        }

        if let colon = token.firstIndex(of: ":") {
            let key = token[..<colon].lowercased()
            let value = String(token[token.index(after: colon)...])
            switch key {
            case "name":
                return value.isEmpty ? nil : .text(value.lowercased())
            case "pid":
                return pid_t(value).map { .pid($0) }
            case "user":
                return value.isEmpty ? nil : .user(value.lowercased())
            case "port":
                return Int(value).map { .port($0) }
            case "is", "not":
                // The start of a state is enough when only one state starts that way: "is:susp".
                let wanted = value.lowercased()
                let matches = flags.contains(wanted) ? [wanted] : (wanted.isEmpty ? [] : flags.filter { $0.hasPrefix(wanted) })
                return matches.count == 1 ? .flag(matches[0], negated: key == "not") : nil
            default:
                // A key nobody defined is a typo, not a name to search for.
                if !key.isEmpty, key.allSatisfy(\.isLetter) { return nil }
            }
        }
        // "cpu=10" is a comparison written with a sign the filter does not have.
        if let equals = token.firstIndex(of: "="), field(named: token[..<equals].lowercased()) != nil { return nil }
        return .text(token.lowercased())
    }

    private static func field(named name: String) -> Field? {
        switch name {
        case "cpu": return .cpu
        case "mem", "memory", "ram": return .memory
        case "power", "energy": return .power
        case "net", "network": return .network
        case "disk", "io": return .disk
        default: return nil
        }
    }

    /// "1GB", "500mb", "1.5g", "200k" and bare numbers (megabytes) all work.
    public static func parseSize(_ text: String) -> Double? {
        let lower = text.lowercased().replacingOccurrences(of: "/s", with: "")
        let digits = lower.prefix { $0.isNumber || $0 == "." }
        guard let number = Double(digits) else { return nil }
        let unit = lower.dropFirst(digits.count).trimmingCharacters(in: .whitespaces)
        switch unit {
        case "b": return number
        case "k", "kb": return number * 1024
        case "", "m", "mb": return number * 1024 * 1024
        case "g", "gb": return number * 1024 * 1024 * 1024
        case "t", "tb": return number * 1024 * 1024 * 1024 * 1024
        default: return nil
        }
    }

    static func parsePower(_ text: String) -> Double? {
        let lower = text.lowercased()
        if lower.hasSuffix("mw") { return Double(lower.dropLast(2)).map { $0 / 1000 } }
        if lower.hasSuffix("w") { return Double(lower.dropLast()) }
        return Double(lower)
    }

    /// True when the filter has something that can single out one process of an app: a name,
    /// a number, a port or an owner. Figures and states describe the app as a whole.
    public var hasIdentityTerms: Bool {
        terms.contains {
            switch $0 {
            case .text, .regex, .pid, .user, .port: return true
            case .compare, .flag: return false
            }
        }
    }

    /// A word is looked for in the name and in the file's own name. The folders above it only
    /// count when the word is itself a path ("/opt/homebrew"): otherwise "core" would match
    /// everything in CoreServices.
    private static func textMatches(_ text: String, _ subject: QuerySubject) -> Bool {
        if subject.name.lowercased().contains(text) { return true }
        let path = subject.path.lowercased()
        return text.contains("/") ? path.contains(text) : (path as NSString).lastPathComponent.contains(text)
    }

    /// `identityOnly` tests just the terms that can single out a process, for deciding which of
    /// an app's processes a filter is about.
    /// `figuresOnly` is the other half: just the figures and states.
    public func matches(_ subject: QuerySubject, identityOnly: Bool = false, figuresOnly: Bool = false) -> Bool {
        for term in terms {
            let isFigure: Bool
            switch term {
            case .compare, .flag: isFigure = true
            default: isFigure = false
            }
            if (identityOnly && isFigure) || (figuresOnly && !isFigure) { continue }
            switch term {
            case .text(let text):
                guard Self.textMatches(text, subject) else { return false }
            case .regex(let regex):
                let name = subject.name
                let inName = regex.firstMatch(in: name, range: NSRange(name.startIndex..., in: name)) != nil
                // Like a plain word: the file's own name, or the whole path if the pattern has a slash.
                let path = regex.pattern.contains("/") ? subject.path : (subject.path as NSString).lastPathComponent
                let inPath = regex.firstMatch(in: path, range: NSRange(path.startIndex..., in: path)) != nil
                guard inName || inPath else { return false }
            case .compare(let field, let comparison, let value):
                let actual: Double
                switch field {
                case .cpu: actual = subject.cpu
                case .memory: actual = Double(subject.memory)
                case .power: actual = subject.power
                case .network: actual = subject.network
                case .disk: actual = subject.disk
                }
                // A figure macOS keeps to itself is unknown, not zero: it is neither above nor
                // below anything.
                if subject.isRestricted, field == .power || field == .disk { return false }
                let holds: Bool
                switch comparison {
                case .greater: holds = actual > value
                case .less: holds = actual < value
                case .greaterOrEqual: holds = actual >= value
                case .lessOrEqual: holds = actual <= value
                }
                guard holds else { return false }
            case .pid(let pid):
                guard subject.pids.contains(pid) else { return false }
            case .user(let user):
                guard subject.users.contains(where: { $0.lowercased() == user }) else { return false }
            case .port(let port):
                guard subject.ports.contains(port) else { return false }
            case .flag(let flag, let negated):
                let value: Bool
                switch flag {
                case "suspended", "paused": value = subject.isSuspended
                case "system", "macos": value = subject.isSystem
                case "app": value = subject.isApp
                case "background": value = !subject.isApp && !subject.isSystem
                default: continue
                }
                guard value != negated else { return false }
            }
        }
        return true
    }
}
