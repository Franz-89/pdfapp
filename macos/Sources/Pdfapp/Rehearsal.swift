#if DEBUG
    import AppKit
    import PdfappCore

    /// Brings a window to a certain state from the command line, to look at it without clicking. Only in debug
    /// builds. Each argument is a step: `add=path`, `tool=rotate`, `set=angle:180`, `password=x` (of the first
    /// locked file), `run`, `stop`, `back`, `continue`, `search=word`, `drop` (files over the window), `ask`
    /// (the password sheet), `remove` (the first file), `undo`, `close`, `quit`, `press=title` (a button of the
    /// sheet), `type=text` (in its field), `escape`, `select=2-4`, `pages=right` (or `left`, `duplicate`,
    /// `delete`, `later`, `divide`, `reset`), `dragging=3-5:9`, `scroll=100`, `zoom=200`, `size=960x640`, `dark`, `light`, `wait=0.5`, `cli=folder` (the
    /// sheet of the command line tool, with that folder in the place of /usr/local/bin).
    @MainActor
    enum Rehearsal {
        static func beginIfAsked(_ controller: MainWindowController) {
            let arguments = CommandLine.arguments
            guard let index = arguments.firstIndex(of: "--rehearse") else { return }
            DispatchQueue.main.async { NSApp.activate(ignoringOtherApps: true) }
            next(Array(arguments[(index + 1)...]), controller)
        }

        private static func next(_ steps: [String], _ controller: MainWindowController) {
            guard let step = steps.first else {
                print("window \(controller.window?.windowNumber ?? 0) \(getpid()) active \(NSApp.isActive)")
                if let sheet = controller.window?.attachedSheet { print("sheet \(sheet.windowNumber)") }
                fflush(stdout)
                return
            }
            let parts = step.split(separator: "=", maxSplits: 1).map(String.init)
            let value = parts.count > 1 ? parts[1] : ""
            let workspace = controller.workspace
            var pause = 0.25
            switch parts[0] {
            case "add": workspace.add([URL(fileURLWithPath: value)])
            case "tool": workspace.act { $0.choose(tool: value) }
            case "set":
                set(value, in: workspace)
                controller.rehearseOptions()
            case "password":
                if let locked = workspace.desk.files.first(where: { $0.state == .locked }) {
                    workspace.act { $0.unlock(file: locked.id, password: value) }
                }
            case "run": workspace.act { $0.start() }
            case "stop": workspace.act { $0.stop() }
            case "back": workspace.act { $0.goBack() }
            case "continue": workspace.act { $0.continueWithResults() }
            case "ask": controller.rehearsePassword()
            case "search":
                controller.rehearseSearch(value)
            case "drop": controller.rehearseDrop()
            case "quit":
                // As an event would, and not from a block of the main queue: the queue would wait for its end.
                NSApp.perform(#selector(NSApplication.terminate(_:)), with: nil, afterDelay: 0)
            case "close": controller.window?.performClose(nil)
            case "type":
                func field(_ view: NSView) -> SecretField? {
                    view as? SecretField ?? view.subviews.lazy.compactMap(field).first
                }
                guard let field = controller.window?.attachedSheet?.contentView.flatMap(field) else { print("no field"); break }
                field.string = value
                field.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
            case "press": press(value, in: controller.window?.attachedSheet?.contentView)
            case "escape":
                guard let sheet = controller.window?.attachedSheet,
                    let event = NSEvent.keyEvent(
                        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                        windowNumber: sheet.windowNumber, context: nil, characters: "\u{1b}",
                        charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)
                else { return print("no sheet") }
                NSApp.postEvent(event, atStart: false)
            case "select":
                let ends = value.split(separator: "-").compactMap { Int($0) }
                controller.rehearsedGrid.rehearseSelection(ends[0] - 1, (ends.last ?? ends[0]) - 1)
            case "pages": page(value, in: controller.rehearsedGrid)
            case "dragging":
                // 3-5:9 is dragging the pages from 3 to 5 before the page 9.
                let numbers = value.split { "-:".contains($0) }.compactMap { Int($0) }
                controller.rehearsedGrid.rehearseDrag(numbers[0] - 1, numbers[1] - 1, to: numbers[2] - 1)
            case "scroll": controller.rehearsedGrid.rehearseScroll(to: (Int(value) ?? 1) - 1)
            case "zoom": controller.rehearsedGrid.rehearseZoom(CGFloat(Double(value) ?? 150))
            case "undo": controller.window?.undoManager?.undo()
            case "remove": workspace.act { $0.remove(ids: Array($0.shown().prefix(1))) }
            case "licenses": (NSApp.delegate as? AppDelegate)?.showLicenses(nil)
            case "size":
                let sides = value.split(separator: "x").compactMap { Double($0) }
                controller.window?.setContentSize(NSSize(width: sides[0], height: sides[1]))
            case "cli":
                if let window = controller.window {
                    let tool = CommandLineTool.bundled(name: appName(), in: URL(fileURLWithPath: value))
                    CommandLineSheet.show(tool, over: window)
                }
            case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
            case "light": NSApp.appearance = NSAppearance(named: .aqua)
            case "wait": pause = Double(value) ?? 0
            default: print("unknown step \(step)")
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + pause) { next(Array(steps.dropFirst()), controller) }
        }

        private static func page(_ command: String, in grid: PageGridController) {
            switch command {
            case "left": grid.perform(.rotateLeft)
            case "right": grid.perform(.rotateRight)
            case "duplicate": grid.perform(.duplicate)
            case "delete": grid.perform(.delete)
            case "later": grid.perform(.later)
            case "divide": grid.perform(.divide)
            case "reset": grid.perform(.reset)
            default: print("unknown command \(command)")
            }
        }

        private static func press(_ title: String, in view: NSView?) {
            guard let view else { return print("no sheet") }
            if let button = view as? NSButton, button.title == title { return button.performClick(nil) }
            view.subviews.forEach { press(title, in: $0) }
        }

        private static func set(_ value: String, in workspace: Workspace) {
            let parts = value.split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2, let option = workspace.desk.options().first(where: { $0.key == parts[0] })
            else { return }
            workspace.act { desk in
                switch option.control {
                case .choice: desk.chooseOption(key: parts[0], value: parts[1])
                case .flag: desk.switchOption(key: parts[0], isOn: parts[1] == "true")
                default: desk.typeOption(key: parts[0], typed: parts[1])
                }
            }
        }
    }
#endif
