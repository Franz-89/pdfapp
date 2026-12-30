import AppKit

/// Keeps the app out of sight while a program drives it: the tests, the rehearsal and the measures. Whoever is
/// working on the computer sees no window and no icon in the Dock, and keeps the keyboard.
///
/// The windows are real: AppKit lays them out and draws them. They are transparent, take no click, and stand beyond
/// the edge of every screen. No sound is played. `PDFAPP_SEEN=1` in the environment shows them, for who wants to look.
@MainActor
enum Unseen {
    static let isOn: Bool = {
        let process = ProcessInfo.processInfo
        if process.environment["PDFAPP_SEEN"] == "1" { return false }
        let isDriven = process.arguments.contains("--rehearse")
            || process.environment.keys.contains { $0.hasPrefix("PDFAPP_MEASURE_") }
        return isDriven || NSClassFromString("XCTestCase") != nil
    }()

    /// For the measures: a window that nobody sees costs less.
    static var remark: String { isOn ? " (out of sight: PDFAPP_SEEN=1 for a real window)" : "" }

    /// To call before the first window, and in an app before `NSApplication.shared`.
    static func prepareIfNeeded() { _ = prepared }

    /// The windows of this program that the system has inside a screen, from any thread.
    nonisolated static func inSight() -> [String] {
        let all = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
        return all.filter { $0[kCGWindowOwnerPID as String] as? Int32 == getpid() }.compactMap { window in
            let bounds = CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary) ?? .null
            var screens: UInt32 = 0
            CGGetDisplaysWithRect(bounds, 0, nil, &screens)
            return screens > 0 ? "\(bounds)" : nil
        }
    }

    /// Whatever shows itself, by a way that is not covered here, does not stay: the program ends. The same when it becomes
    /// the one in front, which takes the keyboard. On a thread of its own, because an open menu keeps the main one.
    private static func watch() {
        let watcher = Thread {
            while true {
                let seen = inSight()
                if !seen.isEmpty { end("a window came inside a screen, \(seen)") }
                if NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() { end("it is the program in front") }
                Thread.sleep(forTimeInterval: 0.1)
            }
        }
        watcher.name = "unseen"
        watcher.start()
        NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: nil) { _ in
            end("it has become active")
        }
    }

    nonisolated private static func end(_ why: String) -> Never {
        FileHandle.standardError.write(Data("Unseen: \(why). The program ends.\n".utf8))
        _exit(86)
    }

    private static let prepared: Void = {
        guard isOn else { return }
        watch()
        // Read when the process presents itself to the system: later the icon would already be in the Dock.
        let about = unsafeBitCast(CFBundleGetInfoDictionary(CFBundleGetMainBundle()), to: CFMutableDictionary.self)
        (about as NSMutableDictionary)["LSBackgroundOnly"] = "1"
        NSApplication.shared.setActivationPolicy(.prohibited)

        for (original, replacement) in [
            (#selector(NSWindow.orderFront(_:)), #selector(NSWindow.unseenOrderFront(_:))),
            (#selector(NSWindow.orderBack(_:)), #selector(NSWindow.unseenOrderBack(_:))),
            (#selector(NSWindow.orderFrontRegardless), #selector(NSWindow.unseenOrderFrontRegardless)),
            (#selector(NSWindow.makeKeyAndOrderFront(_:)), #selector(NSWindow.unseenMakeKeyAndOrderFront(_:))),
            (#selector(NSWindow.order(_:relativeTo:)), #selector(NSWindow.unseenOrder(_:relativeTo:))),
            (#selector(NSWindow.beginSheet(_:completionHandler:)), #selector(NSWindow.unseenBeginSheet(_:completionHandler:))),
            (#selector(NSWindow.setFrame(_:display:)), #selector(NSWindow.unseenSetFrame(_:display:))),
            (#selector(NSWindow.setFrame(_:display:animate:)), #selector(NSWindow.unseenSetFrame(_:display:animate:))),
            (#selector(NSWindow.setFrameOrigin(_:)), #selector(NSWindow.unseenSetFrameOrigin(_:))),
            (#selector(NSWindow.setFrameTopLeftPoint(_:)), #selector(NSWindow.unseenSetFrameTopLeftPoint(_:))),
            (#selector(NSWindow.constrainFrameRect(_:to:)), #selector(NSWindow.unseenConstrain(_:to:))),
            (#selector(setter: NSWindow.alphaValue), #selector(NSWindow.unseenSetAlphaValue(_:))),
            (#selector(NSWindow.noResponder(for:)), #selector(NSWindow.unseenNoResponder(for:))),
        ] {
            exchange(NSWindow.self, original, replacement)
        }
        // A menu follows the pointer over everything, and waits until something is chosen.
        exchange(
            NSMenu.self, #selector(NSMenu.popUp(positioning:at:in:)), #selector(NSMenu.unseenPopUp(positioning:at:in:)))
        let ofClass: AnyClass = object_getClass(NSMenu.self)!
        exchange(
            ofClass, #selector(NSMenu.popUpContextMenu(_:with:for:)), #selector(NSMenu.unseenPopUpContext(_:with:for:)))
        // A right click opens the menu of a view by a way of AppKit's own, and not by the one above.
        exchange(NSView.self, #selector(NSView.rightMouseDown(with:)), #selector(NSView.unseenRightMouseDown(with:)))
        // For the ways that nobody has thought of: a menu that begins to follow the pointer is closed at once.
        NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            let begun = Date()
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu else { return }
                Unseen.menu = menu
                // It has only begun, and does not listen yet: again until it ends.
                let closing = Timer(timeInterval: 0.01, repeats: true) { timer in
                    menu.cancelTrackingWithoutAnimation()
                    if timer.fireDate.timeIntervalSince(begun) > 1 { timer.invalidate() }
                }
                RunLoop.main.add(closing, forMode: .common)
                RunLoop.main.add(closing, forMode: .eventTracking)
            }
        }
        exchange(
            NSApplication.self, #selector(NSApplication.orderFrontCharacterPalette(_:)),
            #selector(NSApplication.unseenCharacterPalette(_:)))
    }()

    private static func exchange(_ kind: AnyClass, _ original: Selector, _ replacement: Selector) {
        guard let one = class_getInstanceMethod(kind, original), let other = class_getInstanceMethod(kind, replacement)
        else { fatalError("no \(original)") }
        method_exchangeImplementations(one, other)
    }

    /// The last menu that would have been shown, for the tests.
    static var menu: NSMenu?

    /// For a picture of a window: a transparent one has nothing to show. It stays beyond the screens.
    static func withoutTransparency<Answer>(_ window: NSWindow, _ take: () -> Answer) -> Answer {
        guard isOn else { return take() }
        window.unseenSetAlphaValue(1)
        defer { window.unseenSetAlphaValue(0) }
        CATransaction.flush()
        return take()
    }

    /// The same rectangle, moved beyond the left edge of every screen, and below, unless it is already there.
    fileprivate static func away(_ frame: NSRect) -> NSRect {
        let all = NSScreen.screens.reduce(NSRect.zero) { $0.union($1.frame) }
        guard frame.maxX > all.minX - 10_000 || frame.maxY > all.minY - 10_000 else { return frame }
        return NSRect(origin: NSPoint(x: all.minX - 20_000, y: all.minY - 20_000), size: frame.size)
    }
}

/// Each calls what it takes the place of, which has its name once they are exchanged.
extension NSWindow {
    fileprivate func hideFromSight() {
        unseenSetAlphaValue(0)
        ignoresMouseEvents = true
        animationBehavior = .none
        unseenSetFrameOrigin(Unseen.away(frame).origin)
    }

    @objc dynamic fileprivate func unseenOrderFront(_ sender: Any?) {
        hideFromSight()
        unseenOrderFront(sender)
    }

    @objc dynamic fileprivate func unseenOrderBack(_ sender: Any?) {
        hideFromSight()
        unseenOrderBack(sender)
    }

    @objc dynamic fileprivate func unseenOrderFrontRegardless() {
        hideFromSight()
        unseenOrderFrontRegardless()
    }

    @objc dynamic fileprivate func unseenMakeKeyAndOrderFront(_ sender: Any?) {
        hideFromSight()
        unseenMakeKeyAndOrderFront(sender)
    }

    @objc dynamic fileprivate func unseenOrder(_ place: NSWindow.OrderingMode, relativeTo other: Int) {
        if place != .out { hideFromSight() }
        unseenOrder(place, relativeTo: other)
    }

    @objc dynamic fileprivate func unseenBeginSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        sheet.hideFromSight()
        unseenBeginSheet(sheet, completionHandler: completionHandler)
    }

    // To show a sheet whole, AppKit slides its window towards the screen.

    @objc dynamic fileprivate func unseenSetFrame(_ frame: NSRect, display: Bool) {
        unseenSetFrame(Unseen.away(frame), display: display)
    }

    @objc dynamic fileprivate func unseenSetFrame(_ frame: NSRect, display: Bool, animate: Bool) {
        unseenSetFrame(Unseen.away(frame), display: display, animate: false)
    }

    @objc dynamic fileprivate func unseenSetFrameOrigin(_ origin: NSPoint) {
        unseenSetFrameOrigin(Unseen.away(NSRect(origin: origin, size: frame.size)).origin)
    }

    @objc dynamic fileprivate func unseenSetFrameTopLeftPoint(_ point: NSPoint) {
        let wanted = NSRect(x: point.x, y: point.y - frame.height, width: frame.width, height: frame.height)
        let away = Unseen.away(wanted)
        unseenSetFrameTopLeftPoint(NSPoint(x: away.minX, y: away.maxY))
    }

    /// AppKit would bring it back on the screen.
    @objc dynamic fileprivate func unseenConstrain(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }

    @objc dynamic fileprivate func unseenSetAlphaValue(_ alpha: CGFloat) { unseenSetAlphaValue(0) }

    /// AppKit would play a sound for a key that nobody wants.
    @objc dynamic fileprivate func unseenNoResponder(for selector: Selector) {}
}

extension NSMenu {
    @objc dynamic fileprivate func unseenPopUp(positioning item: NSMenuItem?, at place: NSPoint, in view: NSView?) -> Bool {
        MainActor.assumeIsolated { Unseen.menu = self }
        return false
    }
}

extension NSMenu {
    @objc dynamic fileprivate class func unseenPopUpContext(_ menu: NSMenu, with event: NSEvent, for view: NSView) {
        MainActor.assumeIsolated { Unseen.menu = menu }
    }
}

extension NSView {
    @objc dynamic fileprivate func unseenRightMouseDown(with event: NSEvent) { Unseen.menu = menu(for: event) }
}

extension NSApplication {
    /// It is the window of another program.
    @objc dynamic fileprivate func unseenCharacterPalette(_ sender: Any?) {}
}
