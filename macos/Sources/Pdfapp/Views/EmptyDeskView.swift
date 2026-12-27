import AppKit

/// What the desk says when there is nothing on it.
final class EmptyDeskView: NSView {
    private let stack = PaperStackView()
    private let title = Label("", font: .systemFont(ofSize: 22, weight: .semibold))
    private let detail = Label(text("app.empty.detail"), color: .secondaryLabelColor)
    private let button = NSButton()

    var onChoose: (() -> Void)?

    /// What the chosen tool takes: PDFs, images.
    var accepts = (pdf: true, images: true) {
        didSet { showTitle() }
    }

    init() {
        super.init(frame: .zero)
        button.title = text("app.action.choose-files")
        button.bezelStyle = .push
        button.controlSize = .large
        button.onAction { [weak self] in self?.onChoose?() }
        title.alignment = .center
        detail.alignment = .center
        title.preferredMaxLayoutWidth = 380
        detail.preferredMaxLayoutWidth = 360
        title.followsWidth = false
        detail.followsWidth = false
        showTitle()

        let column = NSStackView(views: [stack, title, detail, button])
        column.orientation = .vertical
        column.alignment = .centerX
        column.spacing = 8
        column.setCustomSpacing(18, after: stack)
        column.setCustomSpacing(20, after: detail)
        column.translatesAutoresizingMaskIntoConstraints = false
        addSubview(column)
        NSLayoutConstraint.activate([
            column.centerXAnchor.constraint(equalTo: centerXAnchor),
            column.centerYAnchor.constraint(equalTo: safeAreaLayoutGuide.centerYAnchor, constant: -16),
            title.widthAnchor.constraint(lessThanOrEqualToConstant: 380),
            detail.widthAnchor.constraint(lessThanOrEqualToConstant: 360),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 24),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    private func showTitle() {
        let key =
            switch accepts {
            case (true, false): "app.empty.pdf"
            case (false, true): "app.empty.images"
            default: "app.empty.any"
            }
        title.stringValue = text(key)
    }

    func setOpen(_ isOpen: Bool) { stack.setOpen(isOpen) }
}
