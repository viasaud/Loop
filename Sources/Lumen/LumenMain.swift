import AppKit
import LumenCore

@main
enum LumenMain {
    @MainActor
    static func main() {
        // `lumen status`, `lumen top` and friends run in the terminal; anything else opens the app.
        if let code = CLI.run(Array(CommandLine.arguments.dropFirst())) {
            exit(code)
        }
        let application = NSApplication.shared
        let delegate = AppDelegate()
        application.delegate = delegate
        application.run()
    }
}
