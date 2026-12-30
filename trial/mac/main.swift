import AppKit
setvbuf(stdout, nil, _IOLBF, 0)
// A crash must not make the system show its own window.
for s in [SIGTRAP, SIGSEGV, SIGABRT, SIGILL, SIGBUS] { signal(s) { _ in write(2, "crashed\n", 8); _exit(70) } }
let out = CommandLine.arguments[2]
nonisolated(unsafe) var window: NSWindow! = nil
MainActor.assumeIsolated {
    guard Unseen.isOn else { exit(1) }
    Unseen.prepareIfNeeded()
    print("policy", NSApplication.shared.activationPolicy().rawValue, "(2: never in front)")
    window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
    window.orderFront(nil)
    print("window alpha", window.alphaValue, "frame", window.frame)
    guard window.alphaValue == 0, window.frame.maxX < -5000 else { exit(1) }
    measure()
    typing()
    words()
    turned()
    accessible()
}
