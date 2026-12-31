import AppKit
import PdfappCore

/// The panel beside the pages: the properties of what is selected, or of what the tool makes next. The editor says
/// which they are and how each is changed.
@MainActor
final class EditorPanelController: PanelPageController {
    private let heading = Label("", font: .systemFont(ofSize: 20, weight: .semibold))
    private let notes = NSStackView.vertical([], spacing: 8)
    private let fields = NSStackView.vertical([], spacing: 16)
    private let buttons = NSStackView.vertical([], spacing: 8)
    private lazy var signature = SignatureView(Painter(workspace.canvas))
    private let missing = Label("", font: .caption, color: .secondaryLabelColor)
    private let advice: AdviceList
    private let destination: DestinationRow
    private var rows: [PropertyRow] = []
    private var shown: EditorPanel?
    /// Something was done with a control, or typed in a field and confirmed.
    var onDone: (() -> Void)?
    var onTyped: (() -> Void)?
    var onBack: (() -> Void)?

    override init(workspace: Workspace) {
        advice = AdviceList(workspace)
        destination = DestinationRow(workspace)
        super.init(workspace: workspace)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func loadView() {
        super.loadView()
        heading.setAccessibilityRole(.init(rawValue: "AXHeading"))
        let back = backButton(text("app.tools"))
        back.onAction { [weak self] in self?.onBack?() }
        let header = NSStackView.vertical([back], spacing: 4)
        header.setCustomSpacing(12, after: header.arrangedSubviews[0])
        header.addFullWidth(heading)
        header.addFullWidth(notes)
        for part in [header, fields, signature, buttons] { body.addFullWidth(part) }
        footer.addFullWidth(advice)
        footer.addFullWidth(destination)
        footer.addFullWidth(missing)
        workspace.observe { [weak self] change in
            guard let self, self.workspace.isEditing else { return }
            if change.contains(.editor), !self.workspace.canvas.isDragging() { self.refresh() }
            if !change.isDisjoint(with: [.options, .files, .details, .stage]) { self.refreshFooter() }
            if !change.isDisjoint(with: [.stage, .destination]) { self.destination.refresh() }
        }
        refresh()
        refreshFooter()
    }

    private func refreshFooter() {
        advice.refresh()
        let needs = workspace.desk.needs()
        missing.stringValue = needs ?? ""
        missing.isHidden = needs == nil
    }

    private func refresh() {
        guard let panel = workspace.canvas.panel(), panel != shown else { return }
        let before = shown
        shown = panel
        view.setAccessibilityLabel(panel.name)
        heading.stringValue = panel.title
        if panel.notes != before?.notes {
            notes.arrangedSubviews.forEach { $0.removeFromSuperview() }
            panel.notes.forEach { notes.addFullWidth(Label($0, color: .secondaryLabelColor)) }
            notes.isHidden = panel.notes.isEmpty
        }
        showFields(panel)
        // Above the buttons that change it or delete it.
        signature.show(panel.buttons.contains { $0.command == .newSignature } ? workspace.canvas.signature() : nil)
        if panel.buttons != before?.buttons {
            buttons.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for item in panel.buttons { buttons.addFullWidth(button(item)) }
            buttons.isHidden = panel.buttons.isEmpty
        }
    }

    /// Only the controls that are different are made anew: the one in use keeps the focus.
    private func showFields(_ panel: EditorPanel) {
        let groups = PropertyRow.groups(panel.fields)
        if groups.map(PropertyRow.kind) != rows.map(\.kind) {
            let kept = Dictionary(uniqueKeysWithValues: rows.map { ($0.kind, $0) })
            rows.forEach { $0.removeFromSuperview() }
            rows = groups.map { kept[PropertyRow.kind($0)] ?? PropertyRow($0, in: self) }
            rows.forEach(fields.addFullWidth)
            view.window?.recalculateKeyViewLoop()
        }
        fields.isHidden = rows.isEmpty
        zip(rows, groups).forEach { $0.follow($1, mixed: panel.mixed, other: panel.otherColor) }
        ColorPicker.shared.follow(panel.fields)
    }

    private func button(_ item: EditorItem) -> NSButton {
        let button = largeButton(item.label) { [weak self] in
            self?.confirmTyped()
            self?.workspace.edit { _ = $0.run(command: item.command) }
            self?.onDone?()
        }
        button.isEnabled = item.isEnabled
        return button
    }

    /// What is written in a field and not confirmed yet is taken as it is: before saving, and before anything else is done.
    func confirmTyped() { rows.forEach { $0.confirmTyped() } }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 53 { onTyped?() } else { super.keyDown(with: event) }
    }

    override func cancelOperation(_ sender: Any?) { onTyped?() }

    func change(_ change: EditorChange?, isDone: Bool = true) {
        guard let change else { return }
        workspace.edit { $0.change(change: change) }
        if isDone { onDone?() }
    }

    func typed(_ typed: String, for property: EditorProperty) -> EditorChange? {
        workspace.canvas.typedNumber(property: property, typed: typed)
    }
}

/// A property with its label and its control. Those that are only on or off stay together on a line.
@MainActor
final class PropertyRow: NSStackView, NSComboBoxDelegate {
    let kind: String
    private unowned let panel: EditorPanelController
    private var fields: [EditorField] = []
    private var toggles: [NSButton] = []
    private var segments: NSSegmentedControl?
    private var popUp: NSPopUpButton?
    private var number: NSComboBox?
    private var stepper: NSStepper?
    private var colors: ColorRow?
    /// The number is being shown, and nobody has chosen it.
    private var isFollowing = false

    static func groups(_ fields: [EditorField]) -> [[EditorField]] {
        fields.reduce(into: []) { groups, field in
            if case .toggle = field.control, case .toggle? = groups.last?.last?.control {
                groups[groups.count - 1].append(field)
            } else {
                groups.append([field])
            }
        }
    }

    /// The same for two groups that the same controls can show.
    static func kind(_ group: [EditorField]) -> String {
        group.map { field in
            let choices: [String] =
                switch field.control {
                case .choices(let choices): choices.map(\.label)
                case .color(_, _, let choices): choices.map(\.label)
                case .toggle, .number: []
                }
            return ([field.label] + choices).joined(separator: "|")
        }.joined(separator: "+")
    }

    init(_ group: [EditorField], in panel: EditorPanelController) {
        kind = Self.kind(group)
        self.panel = panel
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 7
        switch group[0].control {
        case .toggle: buildToggles(group)
        case .choices(let choices): buildChoices(choices, group[0])
        case .number: buildNumber(group[0])
        case .color: buildColors(group[0])
        }
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private func title(_ words: String) -> Label { Label(words, font: .systemFont(ofSize: 13, weight: .medium), lines: 1) }

    private func buildToggles(_ group: [EditorField]) {
        for (index, field) in group.enumerated() {
            let button = NSButton(title: field.label, target: nil, action: nil)
            button.setButtonType(.pushOnPushOff)
            button.bezelStyle = .push
            let symbols: [EditorProperty: String] = [.bold: "bold", .italic: "italic"]
            if let name = symbols[field.property] {
                button.image = NSImage(systemSymbolName: name, accessibilityDescription: field.label)
                button.imagePosition = .imageOnly
                button.widthAnchor.constraint(equalToConstant: 40).isActive = true
            }
            button.toolTip = field.label
            button.setAccessibilityLabel(field.label)
            button.onAction { [weak self] in
                guard let self, case .toggle(_, let press) = self.fields[index].control else { return }
                self.panel.change(press)
            }
            toggles.append(button)
        }
        let line = NSStackView(views: toggles)
        line.spacing = 6
        addArrangedSubview(line)
    }

    private static let places: [(EditorAlign, String)] = [
        (.left, "text.alignleft"), (.center, "text.aligncenter"), (.right, "text.alignright"),
    ]

    private func buildChoices(_ choices: [EditorChoice], _ field: EditorField) {
        addFullWidth(title(field.label))
        let symbols = choices.map { choice -> String? in
            guard case .align(let align) = choice.change else { return nil }
            return Self.places.first { $0.0 == align }?.1
        }
        let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let widest = choices.map { ($0.label as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        let choose = { [weak self] (index: Int) in
            guard let self, case .choices(let now) = self.fields[0].control, now.indices.contains(index) else { return }
            self.panel.change(now[index].change)
        }
        guard symbols[0] != nil || CGFloat(choices.count) * (widest + 22) <= OptionRow.width else {
            let popUp = NSPopUpButton()
            popUp.addItems(withTitles: choices.map(\.label))
            popUp.setAccessibilityLabel(field.label)
            popUp.onAction { [weak popUp] in choose(popUp?.indexOfSelectedItem ?? -1) }
            addFullWidth(popUp)
            self.popUp = popUp
            return
        }
        let control = NSSegmentedControl(
            labels: choices.map(\.label), trackingMode: .selectOne, target: nil, action: nil)
        control.segmentDistribution = .fillEqually
        control.setAccessibilityLabel(field.label)
        for (index, symbol) in symbols.enumerated() {
            guard let symbol else { continue }
            control.setLabel("", forSegment: index)
            control.setImage(NSImage(systemSymbolName: symbol, accessibilityDescription: choices[index].label), forSegment: index)
            control.setToolTip(choices[index].label, forSegment: index)
        }
        control.onAction { [weak control] in choose(control?.selectedSegment ?? -1) }
        addFullWidth(control)
        segments = control
    }

    private func buildNumber(_ field: EditorField) {
        let number = NSComboBox()
        number.completes = false
        number.numberOfVisibleItems = 10
        number.alignment = .right
        number.widthAnchor.constraint(equalToConstant: 92).isActive = true
        number.setAccessibilityLabel(field.label)
        number.delegate = self
        let stepper = NSStepper()
        stepper.valueWraps = false
        stepper.setAccessibilityLabel(field.label)
        stepper.onAction { [weak self, weak stepper] in
            guard let self, let stepper else { return }
            self.panel.change(numberChange(property: field.property, value: stepper.doubleValue))
        }
        let name = title(field.label)
        name.setContentHuggingPriority(.init(1), for: .horizontal)
        let line = NSStackView(views: [name, number, stepper])
        line.distribution = .fill
        line.spacing = 6
        addFullWidth(line)
        self.number = number
        self.stepper = stepper
    }

    private func buildColors(_ field: EditorField) {
        addFullWidth(title(field.label))
        let colors = ColorRow(field.label) { [weak self] in self?.panel.change($0) } onOther: { [weak self] in
            guard let self, case .color(let now, _, _) = self.fields[0].control else { return }
            ColorPicker.shared.open(field.property, color: now) { [weak self] in self?.panel.change($0, isDone: false) }
        }
        addFullWidth(colors)
        self.colors = colors
    }

    // MARK: What there is now

    func follow(_ group: [EditorField], mixed: String, other: String) {
        fields = group
        isFollowing = true
        defer { isFollowing = false }
        for (button, field) in zip(toggles, group) {
            guard case .toggle(let isOn, _) = field.control else { continue }
            button.allowsMixedState = isOn == nil
            button.state = isOn.map { $0 ? .on : .off } ?? .mixed
            button.setAccessibilityValueDescription(isOn == nil ? mixed : nil)
        }
        switch group[0].control {
        case .toggle: break
        case .choices(let choices):
            let chosen = choices.firstIndex(where: \.isChosen)
            segments?.selectedSegment = chosen ?? -1
            segments?.setAccessibilityValueDescription(chosen == nil ? mixed : nil)
            popUp?.selectItem(at: chosen ?? -1)
            popUp?.setAccessibilityValueDescription(chosen == nil ? mixed : nil)
        case .number(let now):
            guard let number, let stepper else { return }
            stepper.minValue = now.least
            stepper.maxValue = now.most
            stepper.increment = now.step
            stepper.doubleValue = now.value ?? now.least
            stepper.isEnabled = now.value != nil
            // Not under the fingers of who is typing.
            if number.currentEditor() == nil || !isTyping { number.stringValue = now.words }
            number.placeholderString = now.value == nil ? mixed : nil
            let usual = now.usualWords
            if number.objectValues as? [String] != usual {
                number.removeAllItems()
                number.addItems(withObjectValues: usual)
            }
        case .color(let color, let isMixed, let choices):
            colors?.show(choices, color: color, isMixed: isMixed, mixed: mixed, other: other)
        }
    }

    // MARK: A number that is typed

    private var isTyping = false

    func controlTextDidChange(_ notification: Notification) { isTyping = true }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.insertNewline(_:)):
            commit(isDone: true)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            isTyping = false
            restore()
            panel.onTyped?()
            return true
        default: return false
        }
    }

    func controlTextDidEndEditing(_ notification: Notification) { confirmTyped() }

    func confirmTyped() { if isTyping { commit(isDone: false) } }

    func comboBoxSelectionDidChange(_ notification: Notification) {
        guard !isFollowing, let number, let value = number.objectValueOfSelectedItem as? String else { return }
        // The field takes the value only after this.
        isTyping = false
        panel.change(panel.typed(value, for: fields[0].property))
    }

    private func commit(isDone: Bool) {
        guard let number else { return }
        isTyping = false
        let change = panel.typed(number.stringValue, for: fields[0].property)
        panel.change(change, isDone: false)
        restore()
        if isDone { panel.onTyped?() }
    }

    /// What the editor has, also when what was typed is not a number.
    private func restore() {
        if case .number(let now) = fields[0].control { number?.stringValue = now.words }
    }
}

/// The usual colours, and the panel of the system for the others.
@MainActor
final class ColorRow: NSView {
    private let onChange: (EditorChange) -> Void
    private var swatches: [Swatch] = []
    private let other: NSButton
    private static let side: CGFloat = 22
    private static let gap: CGFloat = 5

    init(_ label: String, onChange: @escaping (EditorChange) -> Void, onOther: @escaping () -> Void) {
        self.onChange = onChange
        other = NSButton(title: "", target: nil, action: nil)
        super.init(frame: .zero)
        other.bezelStyle = .push
        other.controlSize = .small
        other.onAction(onOther)
        addSubview(other)
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
        setAccessibilityLabel(label)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }

    func show(_ choices: [EditorColorChoice], color: EditorColor?, isMixed: Bool, mixed: String, other title: String) {
        while swatches.count < choices.count {
            let swatch = Swatch()
            swatches.append(swatch)
            addSubview(swatch)
        }
        for (swatch, choice) in zip(swatches, choices) {
            swatch.show(choice)
            swatch.onAction { [weak self] in self?.onChange(choice.change) }
        }
        other.title = title
        // One that is not among them is on the button of the others.
        let isOther = !isMixed && color != nil && !choices.contains(where: \.isChosen)
        other.image = isOther ? color.map(Swatch.dot) : nil
        other.imagePosition = isOther ? .imageLeading : .noImage
        setAccessibilityValueDescription(isMixed ? mixed : nil)
        needsLayout = true
        invalidateIntrinsicContentSize()
    }

    private var line: Int { max(1, Int((OptionRow.width + Self.gap) / (Self.side + Self.gap))) }

    override var intrinsicContentSize: NSSize {
        let lines = (swatches.count + line - 1) / line
        return NSSize(width: NSView.noIntrinsicMetric, height: CGFloat(lines) * (Self.side + Self.gap) + 3 + 22)
    }

    override func layout() {
        super.layout()
        for (index, swatch) in swatches.enumerated() {
            let step = Self.side + Self.gap
            swatch.frame = NSRect(
                x: CGFloat(index % line) * step, y: CGFloat(index / line) * step, width: Self.side, height: Self.side)
        }
        let size = other.alignmentRect(forFrame: NSRect(origin: .zero, size: other.fittingSize)).size
        other.frame = other.frame(
            forAlignmentRect: NSRect(x: 0, y: bounds.height - 20, width: size.width, height: 19))
    }
}

/// A round button of one colour.
final class Swatch: NSButton {
    private(set) var choice: EditorColorChoice?

    init() {
        super.init(frame: .zero)
        setButtonType(.radio)
        isBordered = false
        title = ""
        focusRingType = .exterior
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func show(_ choice: EditorColorChoice) {
        guard choice != self.choice else { return }
        self.choice = choice
        toolTip = choice.label
        setAccessibilityLabel(choice.label)
        state = choice.isChosen ? .on : .off
        needsDisplay = true
    }

    private var circle: NSRect { bounds.insetBy(dx: 3.5, dy: 3.5) }
    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() { NSBezierPath(ovalIn: bounds.insetBy(dx: 1, dy: 1)).fill() }

    override func draw(_ dirtyRect: NSRect) {
        guard let choice else { return }
        let disc = NSBezierPath(ovalIn: circle)
        (choice.color.flatMap { NSColor(cgColor: $0.cgColor) } ?? .white).setFill()
        disc.fill()
        if choice.color == nil {
            NSGraphicsContext.saveGraphicsState()
            disc.addClip()
            let line = NSBezierPath()
            line.move(to: NSPoint(x: circle.minX, y: circle.minY))
            line.line(to: NSPoint(x: circle.maxX, y: circle.maxY))
            line.lineWidth = 1.5
            NSColor.systemRed.setStroke()
            line.stroke()
            NSGraphicsContext.restoreGraphicsState()
        }
        // An edge of its own, to be seen on a panel of the same colour.
        NSColor.labelColor.withAlphaComponent(NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? 0.8 : 0.22).setStroke()
        disc.lineWidth = 1
        disc.stroke()
        guard choice.isChosen else { return }
        let ring = NSBezierPath(ovalIn: bounds.insetBy(dx: 1, dy: 1))
        ring.lineWidth = 2
        NSColor.controlAccentColor.setStroke()
        ring.stroke()
    }

    static func dot(_ color: EditorColor) -> NSImage {
        NSImage(size: NSSize(width: 11, height: 11), flipped: false) { place in
            let disc = NSBezierPath(ovalIn: place.insetBy(dx: 0.5, dy: 0.5))
            NSColor(cgColor: color.cgColor)?.setFill()
            disc.fill()
            NSColor.labelColor.withAlphaComponent(0.25).setStroke()
            disc.stroke()
            return true
        }
    }
}

/// The panel of the system with all the colours. There is one for all the app.
@MainActor
final class ColorPicker: NSObject {
    static let shared = ColorPicker()
    private var property: EditorProperty?
    private var onChange: ((EditorChange) -> Void)?

    func open(_ property: EditorProperty, color: EditorColor?, onChange: @escaping (EditorChange) -> Void) {
        let panel = NSColorPanel.shared
        self.property = nil
        panel.showsAlpha = false
        panel.isContinuous = true
        if let color, let color = NSColor(cgColor: color.cgColor) { panel.color = color }
        panel.setTarget(self)
        panel.setAction(#selector(picked))
        self.property = property
        self.onChange = onChange
        panel.orderFront(nil)
    }

    @objc func picked(_ sender: NSColorPanel) {
        guard let property, let color = sender.color.usingColorSpace(.sRGB) else { return }
        func byte(_ part: CGFloat) -> UInt8 { UInt8((min(max(part, 0), 1) * 255).rounded()) }
        let chosen = EditorColor(
            red: byte(color.redComponent), green: byte(color.greenComponent), blue: byte(color.blueComponent))
        if let change = colorChange(property: property, color: chosen) { onChange?(change) }
    }

    /// Nothing selected has that colour any more.
    func follow(_ fields: [EditorField]) {
        guard let property, !fields.contains(where: { $0.property == property }) else { return }
        close()
    }

    func close() {
        guard property != nil else { return }
        property = nil
        onChange = nil
        if NSColorPanel.sharedColorPanelExists { NSColorPanel.shared.orderOut(nil) }
    }
}
