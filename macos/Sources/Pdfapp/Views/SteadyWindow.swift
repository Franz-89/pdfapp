import AppKit

/// A window where a second press counts only for what the first one pressed. A job replaces Start with Stop, and
/// a quick one with the buttons of its results, all in the same place: without this, the second click of a double
/// click, or a Return pressed twice, would stop the job or act on what nobody has seen yet. It is the one place
/// for this rule: no button has to know it.
final class SteadyWindow: NSWindow {
    private struct Press {
        weak var view: NSView?
        let wasNothing: Bool

        init(_ view: NSView?) {
            self.view = view
            wasNothing = view == nil
        }

        func isOn(_ other: NSView?) -> Bool { wasNothing ? other == nil : view != nil && view === other }
    }

    private var click: Press?
    private var key: (name: String, press: Press, time: TimeInterval)?
    /// The last key, which is asked about twice: as a key equivalent and as a key.
    private var judged: (event: NSEvent, counts: Bool)?

    /// Takes the place of AppKit in the tests: it gives no click to a window of a process that cannot be in front.
    var delivery: ((NSEvent) -> Void)?

    override func sendEvent(_ event: NSEvent) {
        guard counts(event) else { return }
        if let delivery { delivery(event) } else { super.sendEvent(event) }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        // True: the event is used up.
        counts(event) ? super.performKeyEquivalent(with: event) : true
    }

    private func counts(_ event: NSEvent) -> Bool {
        switch event.type {
        case .leftMouseDown:
            let target = element(at: event.locationInWindow)
            if event.clickCount > 1 { return click?.isOn(target) ?? true }
            click = Press(target)
            return true
        case .keyDown:
            if let judged, judged.event === event { return judged.counts }
            let counts = countsKey(event)
            judged = (event, counts)
            return counts
        default:
            return true
        }
    }

    /// Return, Enter and Space press something. A second one, soon after or held down, is for the same thing.
    private func countsKey(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.isDisjoint(with: [.command, .control, .option]) else { return true }
        let name: String
        let target: NSView?
        switch event.charactersIgnoringModifiers {
        case "\r", "\u{3}": (name, target) = ("return", contentView.flatMap(defaultButton))
        case " ": (name, target) = ("space", element(of: firstResponder as? NSView))
        default: return true
        }
        if let key, key.name == name, event.isARepeat || event.timestamp - key.time <= NSEvent.doubleClickInterval,
            !key.press.isOn(target)
        {
            return false
        }
        key = (name, Press(target), event.timestamp)
        return true
    }

    private func element(at point: NSPoint) -> NSView? {
        // The frame of the window, so that the title bar and the toolbar are there too.
        element(of: contentView?.superview?.hitTest(point))
    }

    /// What a person takes for one thing: a button, a field with its editor, a whole grid or list. The parts of
    /// these may be made anew by the first click.
    private func element(of view: NSView?) -> NSView? {
        if let editor = view as? NSTextView, editor.isFieldEditor { return editor.delegate as? NSView }
        var next = view
        while let current = next {
            if current is NSButton || current is NSTableView || current is NSCollectionView { return current }
            next = current.superview
        }
        return view
    }

    private func defaultButton(in view: NSView) -> NSButton? {
        if let button = view as? NSButton, button.keyEquivalent == "\r" { return button }
        return view.subviews.lazy.compactMap(defaultButton).first
    }
}
