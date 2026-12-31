#if DEBUG
    import AppKit
    import PdfappCore

    /// Brings a window to a certain state from the command line, without clicking and out of sight: see `Unseen`. Only
    /// in debug builds. `picture=path.png` writes what the window shows. Each argument is a step: `add=path`, `tool=rotate`, `set=angle:180`, `password=x` (of the first
    /// locked file), `run`, `stop`, `back`, `continue`, `search=word`, `drop` (files over the window), `ask`
    /// (the password sheet), `remove` (the first file), `undo`, `close`, `quit`, `exit` (at once), `press=title` (a button of the
    /// sheet), `type=text` (in its field), `escape`, `select=2-4`, `pages=right` (or `left`, `duplicate`,
    /// `delete`, `later`, `divide`, `reset`), `dragging=3-5:9`, `scroll=100`, `zoom=200`, `size=960x640`, `dark`, `light`, `wait=0.5`, `open=path` (as from Finder),
    /// `use=rectangle` (a tool of the editor), `drag=1:100,100-300,200` and `click=1:100,100` (page, points of it), `hold=` as `drag` without letting go, `taken` (as while a picture is over the image selected),
    /// `command=duplicate`, `write=text` (`|` is a new line) and `compose=text` in the text being written, `sign=draw` and `sign=done` on the sheet of the signature, `panel` (shows or hides it), `shortcuts=path.png` (the window with the keys), `tell=key` (a passing message), `windows` (prints them), `cli=folder` (the
    /// sheet of the command line tool, with that folder in the place of /usr/local/bin).
    @MainActor
    enum Rehearsal {
        static func beginIfAsked(_ controller: MainWindowController) {
            let arguments = CommandLine.arguments
            guard let index = arguments.firstIndex(of: "--rehearse") else { return }
            if !Unseen.isOn { DispatchQueue.main.async { NSApp.activate(ignoringOtherApps: true) } }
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
            case "exit": exit(0)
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
            case "use": use(value, in: controller)
            case "drag", "click", "hold": drag(value, isClick: parts[0] == "click", isHeld: parts[0] == "hold", in: controller.editor.canvas)
            case "taken": controller.editor.canvas.over.isTaken = true
            case "write":
                controller.editor.canvas.insertText(
                    value.replacingOccurrences(of: "|", with: "\n"), replacementRange: NSRange(location: NSNotFound, length: 0))
            case "sign":
                // `sign=draw` draws on the sheet, and anything else presses its button.
                guard let sheet = controller.signing else { print("no sheet"); break }
                if value == "draw" {
                    for step in 0...80 {
                        let part = CGFloat(step) / 80
                        let at = EditorPoint(x: 70 + 330 * part, y: 95 + 45 * sin(part * 19) * (1 - part / 2) - 20 * part)
                        if step == 0 { sheet.pad.signing.press(at: at) } else { sheet.pad.signing.moved(at: at) }
                    }
                    sheet.pad.signing.release()
                    sheet.pad.changed()
                } else {
                    press(controller.workspace.canvas.signingWords()?.sign ?? "", in: controller.window?.attachedSheet?.contentView)
                }
            case "compose":
                let length = (value as NSString).length
                controller.editor.canvas.setMarkedText(
                    value, selectedRange: NSRange(location: length, length: 0),
                    replacementRange: NSRange(location: NSNotFound, length: 0))
            case "command": command(value, in: controller.editor.canvas)
            case "tell": controller.editor.tell(text(value))
            case "shortcuts":
                (NSApp.delegate as? AppDelegate)?.showShortcuts(nil)
                picture(value, of: (NSApp.delegate as? AppDelegate)?.shortcuts?.window)
            case "panel": (controller.window?.contentViewController as? NSSplitViewController)?.toggleInspector(nil)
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
            // As Finder does.
            case "open": (NSApp.delegate as? AppDelegate)?.application(NSApp, open: [URL(fileURLWithPath: value)])
            case "windows":
                for window in (NSApp.delegate as? AppDelegate)?.windows ?? [] {
                    let stage = window.workspace.desk.stage()
                    print("window: \(window.window?.title ?? "") \(window.window?.subtitle ?? ""), \(stage)")
                }
                fflush(stdout)
            case "picture": picture(value, of: controller.window)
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

        private static func use(_ name: String, in controller: MainWindowController) {
            guard let tool = EditorToolbar.symbols.keys.first(where: { "\($0)" == name }) else { return print("no tool \(name)") }
            controller.editorBar.choose(tool)
        }

        private static func command(_ name: String, in canvas: CanvasView) {
            let commands: [String: EditorCommand] = [
                "duplicate": .duplicate, "delete": .delete, "all": .selectAll, "in": .zoomIn, "out": .zoomOut,
                "actual": .actualSize, "page": .fitPage, "width": .fitWidth, "right": .turn(degrees: 90), "turn": .turn(degrees: 20),
                "escape": .escape, "large": .zoom(zoom: 4),
            ]
            if let command = commands[name] { canvas.run(command) } else { print("no command \(name)") }
        }

        /// `1:100,100-300,200` is on the first page, in its points.
        private static func drag(_ value: String, isClick: Bool, isHeld: Bool, in canvas: CanvasView) {
            let numbers = value.split { ":,-".contains($0) }.compactMap { Double($0) }
            guard let page = canvas.frameShown?.pages.first(where: { Double($0.page) + 1 == numbers[0] }) else { return print("no page") }
            let toWindow = page.toWindow.cgAffine
            let ends = (isClick ? [1, 1] : [1, 3]).map {
                EditorPoint(CGPoint(x: numbers[$0], y: numbers[$0 + 1]).applying(toWindow))
            }
            let held = EditorHeld(shift: false, primary: false, alt: false)
            canvas.workspace.edit { $0.press(at: ends[0], held: held, clicks: 1) }
            if !isClick { canvas.workspace.edit { $0.moved(at: ends[1], held: held) } }
            if !isHeld { canvas.workspace.edit { $0.release(at: ends[1], held: held) } }
        }

        /// Writes what the window shows, with its sheet beside it as `name-sheet.png`. The program that takes pictures of
        /// the screen does not see a window that is out of sight.
        private static func picture(_ path: String, of window: NSWindow?) {
            typealias Take = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
            // Swift no longer has the name of this function. It is only for the pictures of our own window.
            guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage") else {
                return print("no picture")
            }
            let take = unsafeBitCast(symbol, to: Take.self)
            for (window, name) in [(window, path), (window?.attachedSheet, path.replacingOccurrences(of: ".png", with: "-sheet.png"))] {
                guard let window else { continue }
                window.displayIfNeeded()
                CATransaction.flush()
                let image = Unseen.withoutTransparency(window) {
                    // Only this window, without its shadow, in all its pixels.
                    take(.null, 1 << 3, UInt32(window.windowNumber), 1 << 0 | 1 << 3)?.takeRetainedValue()
                }
                // The system has none of an alert that nobody has seen: it draws itself, without its background.
                let itself = window.contentView.flatMap { view -> NSBitmapImageRep? in
                    let picture = view.bitmapImageRepForCachingDisplay(in: view.bounds)
                    picture.map { view.cacheDisplay(in: view.bounds, to: $0) }
                    return picture
                }
                guard let data = (image.map(NSBitmapImageRep.init) ?? itself)?.representation(using: .png, properties: [:])
                else { print("no picture of \(name)"); continue }
                try? data.write(to: URL(fileURLWithPath: name))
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
