import AppKit

/// Calls a closure from a control. The control keeps it alive.
final class Handler: NSObject {
    private let run: () -> Void

    init(_ run: @escaping () -> Void) { self.run = run }

    @objc func fire(_ sender: Any?) { run() }
}

extension NSControl {
    private static var key: UInt8 = 0

    func onAction(_ run: @escaping () -> Void) {
        let handler = Handler(run)
        objc_setAssociatedObject(self, &Self.key, handler, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        target = handler
        action = #selector(Handler.fire(_:))
    }
}

enum Motion {
    static var isReduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    /// Runs the changes with an animation, or at once for those who asked the system for less motion.
    @MainActor
    static func animate(_ duration: TimeInterval = 0.2, _ changes: () -> Void, then: (() -> Void)? = nil) {
        NSAnimationContext.runAnimationGroup { context in
            context.duration = isReduced ? 0 : duration
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            context.allowsImplicitAnimation = !isReduced
            changes()
        } completionHandler: {
            then?()
        }
    }
}

/// Tells something to those who use VoiceOver.
@MainActor
func announce(_ message: String) {
    NSAccessibility.post(
        element: NSApp.mainWindow ?? NSApp as Any, notification: .announcementRequested,
        userInfo: [
            .announcement: message, .priority: NSAccessibilityPriorityLevel.high.rawValue,
        ])
}

/// A label that wraps to the width it is given.
final class Label: NSTextField {
    /// False for a label that has a `preferredMaxLayoutWidth` of its own, and may be narrower.
    var followsWidth = true

    init(
        _ string: String, font: NSFont = .systemFont(ofSize: NSFont.systemFontSize),
        color: NSColor = .labelColor, lines: Int = 0
    ) {
        super.init(frame: .zero)
        stringValue = string
        self.font = font
        textColor = color
        isEditable = false
        isSelectable = false
        isBordered = false
        drawsBackground = false
        maximumNumberOfLines = lines
        lineBreakMode = lines == 1 ? .byTruncatingTail : .byWordWrapping
        cell?.truncatesLastVisibleLine = lines > 0
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        setContentHuggingPriority(.defaultLow, for: .horizontal)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func layout() {
        super.layout()
        // Without this a label in a stack asks for the height of one very long line.
        if maximumNumberOfLines != 1, followsWidth, preferredMaxLayoutWidth != bounds.width {
            preferredMaxLayoutWidth = bounds.width
        }
    }
}

extension NSColor {
    private static func adaptive(light: CGFloat, dark: CGFloat) -> NSColor {
        NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return NSColor(white: isDark ? dark : light, alpha: 1)
        }
    }

    /// The desk is a little darker than the panel, so that the sheets stand out on it.
    static let desk = adaptive(light: 0.925, dark: 0.115)
    static let panel = adaptive(light: 0.985, dark: 0.165)
}

extension NSFont {
    static let caption = NSFont.systemFont(ofSize: NSFont.smallSystemFontSize)
}

@MainActor
func symbolView(_ name: String, size: CGFloat, weight: NSFont.Weight = .regular, color: NSColor) -> NSImageView {
    let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
        .withSymbolConfiguration(.init(pointSize: size, weight: weight))
    let view = NSImageView(image: image ?? NSImage())
    view.contentTintColor = color
    view.setAccessibilityElement(false)
    view.setContentHuggingPriority(.required, for: .horizontal)
    view.setContentCompressionResistancePriority(.required, for: .horizontal)
    return view
}

extension NSStackView {
    static func vertical(_ views: [NSView], spacing: CGFloat) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = spacing
        return stack
    }

    /// Adds a view as wide as the stack.
    func addFullWidth(_ view: NSView) {
        addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: widthAnchor).isActive = true
    }
}

extension NSView {
    func fill(_ parent: NSView, insets: NSEdgeInsets = .init()) {
        translatesAutoresizingMaskIntoConstraints = false
        parent.addSubview(self)
        NSLayoutConstraint.activate([
            leadingAnchor.constraint(equalTo: parent.leadingAnchor, constant: insets.left),
            trailingAnchor.constraint(equalTo: parent.trailingAnchor, constant: -insets.right),
            topAnchor.constraint(equalTo: parent.topAnchor, constant: insets.top),
            bottomAnchor.constraint(equalTo: parent.bottomAnchor, constant: -insets.bottom),
        ])
    }
}

/// Content that scrolls from the top.
final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}
