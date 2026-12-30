import AppKit
import PdfappCore

/// An option with its label, the control for its kind, its hint and what is wrong with it.
@MainActor
final class OptionRow: NSStackView, NSTextFieldDelegate {
    let key: String
    private let workspace: Workspace
    private let hint = Label("", font: .caption, color: .secondaryLabelColor)
    private(set) var focus: NSView?
    private weak var numberField: NSTextField?
    private weak var stepper: NSStepper?

    /// The room for a control in the panel.
    static let width = PanelController.width - 2 * PanelController.margin

    init(_ option: DeskOption, workspace: Workspace) {
        key = option.key
        self.workspace = workspace
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 6
        // A yes or no has its label beside the box.
        if case .flag = option.control {} else {
            addFullWidth(Label(option.label, font: .systemFont(ofSize: 13, weight: .medium)))
        }
        build(option)
        addFullWidth(hint)
        follow(option)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private func type(_ typed: String) { workspace.act { $0.typeOption(key: key, typed: typed) } }

    private func build(_ option: DeskOption) {
        switch option.control {
        case .choice(let choices, let chosen):
            buildChoice(choices, chosen: chosen, label: option.label)

        case .number(let min, let max, let typed):
            let field = NSTextField(string: typed)
            field.bezelStyle = .roundedBezel
            field.alignment = .right
            field.delegate = self
            field.widthAnchor.constraint(equalToConstant: 64).isActive = true
            field.setAccessibilityLabel(option.label)
            let stepper = NSStepper()
            stepper.minValue = Double(min)
            stepper.maxValue = Double(max)
            stepper.valueWraps = false
            stepper.integerValue = Int(typed) ?? Int(min)
            stepper.setAccessibilityLabel(option.label)
            stepper.onAction { [weak self, weak stepper] in
                guard let self, let stepper else { return }
                self.numberField?.integerValue = stepper.integerValue
                self.type(String(stepper.integerValue))
            }
            let line = NSStackView(views: [field, stepper])
            line.spacing = 4
            addArrangedSubview(line)
            numberField = field
            self.stepper = stepper
            focus = field

        case .flag(let isOn):
            let box = NSButton(checkboxWithTitle: option.label, target: nil, action: nil)
            box.state = isOn ? .on : .off
            box.onAction { [weak box, workspace, key] in
                workspace.act { $0.switchOption(key: key, isOn: box?.state == .on) }
            }
            addArrangedSubview(box)
            focus = box

        case .password(let typed):
            let field = SecretField(label: option.label) { [weak self] in self?.type($0) }
            field.string = typed
            addFullWidth(field)
            focus = field.input

        case .text(let typed), .pages(let typed):
            let field = NSTextField(string: typed)
            field.bezelStyle = .roundedBezel
            field.placeholderString = option.placeholder
            field.delegate = self
            field.setAccessibilityLabel(option.label)
            field.setAccessibilityHelp(option.hint)
            addFullWidth(field)
            focus = field
        }
    }

    /// Side by side when the words fit, otherwise one under the other.
    private func buildChoice(_ choices: [OptionChoice], chosen: String, label: String) {
        let choose = { [workspace, key] (choice: OptionChoice) in
            workspace.act { $0.chooseOption(key: key, value: choice.value) }
        }
        let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let widest = choices.map { ($0.label as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        if CGFloat(choices.count) * (widest + 22) <= Self.width {
            let control = NSSegmentedControl(
                labels: choices.map(\.label), trackingMode: .selectOne, target: nil, action: nil)
            control.segmentDistribution = .fillEqually
            control.selectedSegment = choices.firstIndex { $0.value == chosen } ?? 0
            control.setAccessibilityLabel(label)
            control.onAction { [weak control] in
                guard let index = control?.selectedSegment, choices.indices.contains(index) else { return }
                choose(choices[index])
            }
            addFullWidth(control)
            focus = control
            return
        }
        let column = NSStackView.vertical([], spacing: 7)
        column.setAccessibilityElement(true)
        column.setAccessibilityRole(.radioGroup)
        column.setAccessibilityLabel(label)
        for choice in choices {
            // Buttons in the same place with the same action are one group for AppKit.
            let button = NSButton(radioButtonWithTitle: choice.label, target: nil, action: nil)
            button.state = choice.value == chosen ? .on : .off
            button.onAction { choose(choice) }
            column.addArrangedSubview(button)
            if choice.value == chosen { focus = button }
        }
        addArrangedSubview(column)
    }

    /// Shows what the desk says now: what to correct, in the place of the hint, and the pages chosen in the grid.
    func follow(_ option: DeskOption) {
        if case .pages(let typed) = option.control, let field = focus as? NSTextField, field.stringValue != typed {
            field.stringValue = typed
        }
        if case .number(_, _, let typed) = option.control, option.problem == nil, let number = Int(typed) {
            stepper?.integerValue = number
        }
        let message = option.problem ?? option.hint
        hint.stringValue = message ?? ""
        hint.isHidden = message == nil
        hint.textColor = option.problem == nil ? .secondaryLabelColor : .systemRed
    }

    func controlTextDidChange(_ notification: Notification) {
        if let field = notification.object as? NSTextField { type(field.stringValue) }
    }
}

/// A field for a password, with an eye to check what was typed.
@MainActor
final class SecretField: NSView, NSTextFieldDelegate {
    private let covered = NSSecureTextField()
    private let plain = NSTextField()
    private let eye = NSButton()
    private let onChange: (String) -> Void
    private var isShown = false

    var input: NSTextField { isShown ? plain : covered }

    var string: String {
        get { input.stringValue }
        set {
            covered.stringValue = newValue
            plain.stringValue = newValue
        }
    }

    init(label: String, onChange: @escaping (String) -> Void) {
        self.onChange = onChange
        super.init(frame: .zero)
        for field in [covered, plain] {
            field.delegate = self
            field.bezelStyle = .roundedBezel
            field.setAccessibilityLabel(label)
            field.translatesAutoresizingMaskIntoConstraints = false
            // Neither spelling nor suggestions should see it.
            field.isAutomaticTextCompletionEnabled = false
            addSubview(field)
            NSLayoutConstraint.activate([
                field.leadingAnchor.constraint(equalTo: leadingAnchor),
                field.topAnchor.constraint(equalTo: topAnchor),
                field.bottomAnchor.constraint(equalTo: bottomAnchor),
            ])
        }
        plain.isHidden = true
        eye.isBordered = false
        eye.translatesAutoresizingMaskIntoConstraints = false
        eye.onAction { [weak self] in self?.toggle() }
        addSubview(eye)
        NSLayoutConstraint.activate([
            covered.trailingAnchor.constraint(equalTo: eye.leadingAnchor, constant: -6),
            plain.trailingAnchor.constraint(equalTo: eye.leadingAnchor, constant: -6),
            eye.trailingAnchor.constraint(equalTo: trailingAnchor),
            eye.centerYAnchor.constraint(equalTo: centerYAnchor),
            eye.widthAnchor.constraint(equalToConstant: 24),
        ])
        showEye()
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private func toggle() {
        let hadFocus = input.currentEditor() != nil
        string = input.stringValue
        isShown.toggle()
        covered.isHidden = isShown
        plain.isHidden = !isShown
        showEye()
        if hadFocus { window?.makeFirstResponder(input) }
    }

    private func showEye() {
        let label = text(isShown ? "app.password.hide" : "app.password.show")
        eye.image = NSImage(systemSymbolName: isShown ? "eye.slash" : "eye", accessibilityDescription: label)
        eye.toolTip = label
    }

    func controlTextDidChange(_ notification: Notification) { onChange(input.stringValue) }
}
