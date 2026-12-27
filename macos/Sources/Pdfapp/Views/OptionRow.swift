import AppKit
import PdfappCore

/// An option with its label, the control for its kind, its hint and what is wrong with it.
@MainActor
final class OptionRow: NSStackView, NSTextFieldDelegate {
    let option: ToolOption
    private let form: OptionsForm
    private let hint = Label("", font: .caption, color: .secondaryLabelColor)
    private(set) var focus: NSView?
    private var secret: SecretField?
    private weak var numberField: NSTextField?
    private weak var stepper: NSStepper?

    /// The room for a control in the panel.
    static let width = PanelController.width - 2 * PanelController.margin

    init(option: ToolOption, form: OptionsForm) {
        self.option = option
        self.form = form
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 6
        // A yes or no has its label beside the box.
        if case .flag = option.kind {} else {
            addFullWidth(Label(option.label, font: .systemFont(ofSize: 13, weight: .medium)))
        }
        build()
        addFullWidth(hint)
        showProblem(nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// Pages that can be left out, to mean all of them: an empty field says it better than `1-`.
    private var hasDefaultPages: Bool {
        if case .pageRange(.some) = option.kind { true } else { false }
    }

    private func build() {
        let key = option.key
        switch option.kind {
        case .choice(let choices, _):
            buildChoice(choices)

        case .number(let min, let max, _):
            var current = min
            if case .number(let number)? = form.value(key) { current = number }
            let field = NSTextField(string: String(current))
            field.bezelStyle = .roundedBezel
            field.alignment = .right
            field.delegate = self
            field.widthAnchor.constraint(equalToConstant: 64).isActive = true
            field.setAccessibilityLabel(option.label)
            let stepper = NSStepper()
            stepper.minValue = Double(min)
            stepper.maxValue = Double(max)
            stepper.valueWraps = false
            stepper.integerValue = Int(current)
            stepper.setAccessibilityLabel(option.label)
            stepper.onAction { [weak self, weak stepper] in
                guard let self, let stepper else { return }
                self.numberField?.integerValue = stepper.integerValue
                self.form.set(key, .number(number: Int64(stepper.integerValue)))
            }
            let line = NSStackView(views: [field, stepper])
            line.spacing = 4
            addArrangedSubview(line)
            numberField = field
            self.stepper = stepper
            focus = field

        case .flag:
            let box = NSButton(checkboxWithTitle: option.label, target: nil, action: nil)
            if case .flag(let isOn)? = form.value(key) { box.state = isOn ? .on : .off }
            box.onAction { [weak box, form] in form.set(key, .flag(flag: box?.state == .on)) }
            addArrangedSubview(box)
            focus = box

        case .password:
            let field = SecretField(label: option.label) { [form] in form.set(key, .password(password: $0)) }
            field.string = form.string(key)
            addFullWidth(field)
            secret = field
            focus = field.input

        case .text, .pageRange, .pageList:
            let field = NSTextField(string: form.string(key))
            field.bezelStyle = .roundedBezel
            if hasDefaultPages { field.placeholderString = text("app.pages.all") }
            field.delegate = self
            field.setAccessibilityLabel(option.label)
            field.setAccessibilityHelp(option.hint)
            addFullWidth(field)
            focus = field
        }
    }

    /// Side by side when the words fit, otherwise one under the other.
    private func buildChoice(_ choices: [Choice]) {
        let key = option.key
        let current = form.string(key)
        let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let widest = choices.map { ($0.label as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        if CGFloat(choices.count) * (widest + 22) <= Self.width {
            let control = NSSegmentedControl(
                labels: choices.map(\.label), trackingMode: .selectOne, target: nil, action: nil)
            control.segmentDistribution = .fillEqually
            control.selectedSegment = choices.firstIndex { $0.value == current } ?? 0
            control.setAccessibilityLabel(option.label)
            control.onAction { [weak control, form] in
                guard let index = control?.selectedSegment, choices.indices.contains(index) else { return }
                form.set(key, .text(text: choices[index].value))
            }
            addFullWidth(control)
            focus = control
            return
        }
        let column = NSStackView.vertical([], spacing: 7)
        column.setAccessibilityElement(true)
        column.setAccessibilityRole(.radioGroup)
        column.setAccessibilityLabel(option.label)
        for choice in choices {
            // Buttons in the same place with the same action are one group for AppKit.
            let button = NSButton(radioButtonWithTitle: choice.label, target: nil, action: nil)
            button.state = choice.value == current ? .on : .off
            button.onAction { [form] in form.set(key, .text(text: choice.value)) }
            column.addArrangedSubview(button)
            if choice.value == current { focus = button }
        }
        addArrangedSubview(column)
    }

    /// Shows a text that was changed somewhere else, such as by selecting pages.
    func follow() {
        guard case .pageRange = option.kind, let field = focus as? NSTextField else { return }
        let current = form.string(option.key)
        if field.stringValue != current { field.stringValue = current }
    }

    /// Shows what to correct in the place of the hint.
    func showProblem(_ problem: String?) {
        let message = problem ?? (hasDefaultPages ? text("app.pages.all.hint") : option.hint)
        hint.stringValue = message ?? ""
        hint.isHidden = message == nil
        hint.textColor = problem == nil ? .secondaryLabelColor : .systemRed
    }

    func controlTextDidChange(_ notification: Notification) {
        guard let field = notification.object as? NSTextField else { return }
        guard case .number(let min, let max, _) = option.kind else {
            return form.set(option.key, .text(text: field.stringValue))
        }
        if let number = Int64(field.stringValue.trimmingCharacters(in: .whitespaces)), number >= min, number <= max {
            stepper?.integerValue = Int(number)
            form.set(option.key, .number(number: number))
        } else {
            // Kept as it is, so that the job does not start with a number the person did not write.
            form.set(option.key, .text(text: field.stringValue))
        }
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
