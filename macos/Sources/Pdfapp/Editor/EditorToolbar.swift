import AppKit
import PdfappCore

/// The bar of the window while the pages are edited: the tools, undo and redo, and the button that saves.
@MainActor
final class EditorToolbar: NSObject, NSToolbarDelegate, NSToolbarItemValidation {
    let toolbar = NSToolbar(identifier: "editor")
    private let workspace: Workspace
    private let tools = NSSegmentedControl()
    private let save = NSButton()
    private var groups: [EditorToolGroup] = []
    private var items: [NSToolbarItem.Identifier: NSToolbarItem] = [:]
    /// The keys go back to the pages.
    var onDone: (() -> Void)?

    /// What this app can already make.
    static let ready: Set<EditorTool> = [.select, .rectangle, .ellipse, .line, .arrow]

    /// Without the commands of a text, as long as there is no tool to write one.
    static func usable(_ entries: [EditorItem?]) -> [EditorItem?] {
        guard !ready.contains(.text) else { return entries }
        let left = entries.filter { ![.editText, .bold, .italic].contains($0?.command) }
        return left.last == .some(nil) ? left.dropLast() : left
    }

    static let symbols: [EditorTool: String] = [
        .select: "cursorarrow", .text: "character.textbox", .image: "photo", .highlight: "highlighter",
        .rectangle: "rectangle", .ellipse: "oval", .line: "line.diagonal", .arrow: "arrow.up.right",
        .ink: "scribble", .signature: "signature",
    ]

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init()
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        toolbar.centeredItemIdentifiers = [.editorTools]
        tools.trackingMode = .selectOne
        tools.segmentStyle = .automatic
        tools.onAction { [weak self] in self?.pressed() }
        save.bezelStyle = .toolbar
        save.title = text("app.editor.unsaved.save")
        save.bezelColor = .controlAccentColor
        save.onAction { [weak self] in
            self?.workspace.confirmTyped()
            self?.workspace.act { $0.start() }
        }
        toolbar.delegate = self
        workspace.observe { [weak self] change in
            guard let self, self.workspace.isEditing else { return }
            if !change.isDisjoint(with: [.editor, .options, .stage]), !self.workspace.canvas.isDragging() { self.refresh() }
        }
    }

    // MARK: The tools

    /// Those that are ready, in their groups.
    static func groups(_ canvas: Canvas) -> [EditorToolGroup] {
        canvas.tools().compactMap { group in
            let tools = group.tools.filter { ready.contains($0.tool) }
            return tools.isEmpty ? nil : EditorToolGroup(label: group.label, tools: tools)
        }
    }

    func refresh() {
        let groups = Self.groups(workspace.canvas)
        if groups != self.groups { show(groups) }
        save.isEnabled = workspace.desk.canRun()
        for (identifier, command) in [(NSToolbarItem.Identifier.editorUndo, EditorCommand.undo), (.editorRedo, .redo)] {
            guard let entry = workspace.canvas.item(command: command), let item = items[identifier] else { continue }
            item.label = entry.label
            item.toolTip = [entry.label, entry.shortcut?.words].compactMap { $0 }.joined(separator: "  ")
            item.isEnabled = entry.isEnabled
        }
    }

    private func show(_ groups: [EditorToolGroup]) {
        let isNew = groups.map { $0.tools.map(\.tool) } != self.groups.map { $0.tools.map(\.tool) }
        self.groups = groups
        if isNew { tools.segmentCount = groups.count }
        for (index, group) in groups.enumerated() {
            let chosen = group.tools.first(where: \.isChosen)
            let shown = chosen ?? group.tools[0]
            let name = group.label ?? shown.label
            let symbol = group.label != nil && chosen == nil ? "square.on.circle" : Self.symbols[shown.tool] ?? "questionmark"
            let picture = NSImage(systemSymbolName: symbol, accessibilityDescription: chosen.map { "\(name): \($0.label)" } ?? name)
            tools.setImage(picture, forSegment: index)
            tools.setToolTip(group.label.map { $0 } ?? "\(shown.label). \(shown.hint)", forSegment: index)
            tools.setWidth(group.label == nil ? 38 : 48, forSegment: index)
            tools.setSelected(chosen != nil, forSegment: index)
            if group.label != nil {
                tools.setMenu(menu(group), forSegment: index)
                tools.setShowsMenuIndicator(true, forSegment: index)
            }
        }
        if !groups.contains(where: { $0.tools.contains(where: \.isChosen) }) { tools.selectedSegment = -1 }
        if isNew { tools.sizeToFit() }
        items[.editorTools]?.menuFormRepresentation?.submenu = menu(
            EditorToolGroup(label: nil, tools: groups.flatMap(\.tools)))
    }

    private func menu(_ group: EditorToolGroup) -> NSMenu {
        let menu = NSMenu()
        for tool in group.tools {
            let item = NSMenuItem(title: tool.label, action: #selector(chooseTool), keyEquivalent: "")
            item.target = self
            item.representedObject = tool.tool
            item.toolTip = tool.hint
            item.image = Self.symbols[tool.tool].flatMap { NSImage(systemSymbolName: $0, accessibilityDescription: nil) }
            item.state = tool.isChosen ? .on : .off
            menu.addItem(item)
        }
        return menu
    }

    @objc func chooseTool(_ sender: NSMenuItem) {
        if let tool = sender.representedObject as? EditorTool { choose(tool) }
    }

    private func pressed() {
        guard groups.indices.contains(tools.selectedSegment) else { return }
        let group = groups[tools.selectedSegment]
        choose((group.tools.first(where: \.isChosen) ?? group.tools[0]).tool)
    }

    func choose(_ tool: EditorTool) {
        workspace.confirmTyped()
        workspace.edit { $0.chooseTool(tool: tool) }
        // A tool that is only a question, or the same as before, leaves the marks as they were.
        groups = []
        refresh()
        onDone?()
    }

    // MARK: The bar

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [
            .flexibleSpace, .editorTools, .flexibleSpace, .editorUndo, .editorRedo, .inspectorTrackingSeparator, .flexibleSpace,
            .editorSave, .toggleInspector,
        ]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(
        _ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
        willBeInsertedIntoToolbar flag: Bool
    ) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: identifier)
        switch identifier {
        case .editorTools:
            item.view = tools
            item.label = text("app.tools")
            let overflow = NSMenuItem(title: text("app.tools"), action: nil, keyEquivalent: "")
            overflow.submenu = NSMenu()
            item.menuFormRepresentation = overflow
            item.visibilityPriority = .high
        case .editorSave:
            item.view = save
            item.label = save.title
            item.toolTip = "\(save.title)  ⌘S"
            item.menuFormRepresentation = NSMenuItem(
                title: save.title, action: #selector(MainWindowController.start), keyEquivalent: "")
            item.visibilityPriority = .high
        case .editorUndo, .editorRedo:
            let isUndo = identifier == .editorUndo
            item.image = NSImage(
                systemSymbolName: isUndo ? "arrow.uturn.backward" : "arrow.uturn.forward", accessibilityDescription: nil)
            item.isBordered = true
            item.autovalidates = false
            item.target = self
            item.action = isUndo ? #selector(undo) : #selector(redo)
        default: return nil
        }
        items[identifier] = item
        return item
    }

    @objc private func undo() {
        workspace.confirmTyped()
        workspace.undo.undo()
        onDone?()
    }

    @objc private func redo() {
        workspace.confirmTyped()
        workspace.undo.redo()
        onDone?()
    }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool { item.isEnabled }
}

extension NSToolbarItem.Identifier {
    static let editorTools = NSToolbarItem.Identifier("editor-tools")
    static let editorUndo = NSToolbarItem.Identifier("editor-undo")
    static let editorRedo = NSToolbarItem.Identifier("editor-redo")
    static let editorSave = NSToolbarItem.Identifier("editor-save")
}
