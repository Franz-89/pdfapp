#if DEBUG
    import AppKit
    import PdfappCore

    /// Brings a window to a certain state from the command line, to look at it without clicking. Only in debug
    /// builds. Each argument is a step: `add=path`, `tool=rotate`, `set=angle:180`, `password=x` (of the first
    /// locked file), `run`, `stop`, `back`, `continue`, `search=word`, `drop` (files over the window), `ask`
    /// (the password sheet), `remove` (the first file), `undo`, `close`, `quit`, `press=title` (a button of the
    /// sheet), `escape`, `size=960x640`, `dark`, `light`, `wait=0.5`.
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
                fflush(stdout)
                return
            }
            let parts = step.split(separator: "=", maxSplits: 1).map(String.init)
            let value = parts.count > 1 ? parts[1] : ""
            let workspace = controller.workspace
            var pause = 0.25
            switch parts[0] {
            case "add": workspace.add([URL(fileURLWithPath: value)])
            case "tool": Catalogue.tool(value).map(workspace.choose)
            case "set":
                set(value, in: workspace.form)
                controller.rehearseOptions()
            case "password":
                workspace.lockedFiles.first.map { workspace.unlock($0, with: value) { _ in } }
            case "run": workspace.start()
            case "stop": workspace.stop()
            case "back": workspace.goBack()
            case "continue": workspace.continueWithResults()
            case "ask": controller.rehearsePassword()
            case "search":
                controller.rehearseSearch(value)
            case "drop": controller.rehearseDrop()
            case "quit":
                // As an event would, and not from a block of the main queue: the queue would wait for its end.
                NSApp.perform(#selector(NSApplication.terminate(_:)), with: nil, afterDelay: 0)
            case "close": controller.window?.performClose(nil)
            case "press": press(value, in: controller.window?.attachedSheet?.contentView)
            case "escape":
                guard let sheet = controller.window?.attachedSheet,
                    let event = NSEvent.keyEvent(
                        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                        windowNumber: sheet.windowNumber, context: nil, characters: "\u{1b}",
                        charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)
                else { return print("no sheet") }
                NSApp.postEvent(event, atStart: false)
            case "undo": controller.window?.undoManager?.undo()
            case "remove": workspace.files.first.map { workspace.remove([$0.id]) }
            case "size":
                let sides = value.split(separator: "x").compactMap { Double($0) }
                controller.window?.setContentSize(NSSize(width: sides[0], height: sides[1]))
            case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
            case "light": NSApp.appearance = NSAppearance(named: .aqua)
            case "wait": pause = Double(value) ?? 0
            default: print("unknown step \(step)")
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + pause) { next(Array(steps.dropFirst()), controller) }
        }

        private static func press(_ title: String, in view: NSView?) {
            guard let view else { return print("no sheet") }
            if let button = view as? NSButton, button.title == title { return button.performClick(nil) }
            view.subviews.forEach { press(title, in: $0) }
        }

        private static func set(_ value: String, in form: OptionsForm?) {
            let parts = value.split(separator: ":", maxSplits: 1).map(String.init)
            guard let form, parts.count == 2, let option = form.tool.options.first(where: { $0.key == parts[0] })
            else { return }
            switch option.kind {
            case .number: form.set(parts[0], .number(number: Int64(parts[1]) ?? 1))
            case .flag: form.set(parts[0], .flag(flag: parts[1] == "true"))
            case .password: form.set(parts[0], .password(password: parts[1]))
            default: form.set(parts[0], .text(text: parts[1]))
            }
        }
    }
#endif
