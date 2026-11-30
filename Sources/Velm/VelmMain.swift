import AppKit
import VelmCore

@main
enum VelmMain {
    @MainActor
    static func main() {
        // `velm status`, `velm top` and friends run in the terminal; anything else opens the app.
        if let code = CLI.run(Array(CommandLine.arguments.dropFirst())) {
            exit(code)
        }
        let application = NSApplication.shared
        let delegate = AppDelegate()
        application.delegate = delegate
        application.run()
    }
}
