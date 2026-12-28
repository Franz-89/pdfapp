import AppKit
import PdfappCore

@MainActor
enum MainMenu {
    static func install() {
        let bar = NSMenu()
        for menu in [app(), file(), edit(), pages(), tools(), window()] {
            let item = NSMenuItem()
            item.submenu = menu
            bar.addItem(item)
        }
        NSApp.mainMenu = bar
    }

    private static func item(
        _ key: String, _ action: Selector?, _ shortcut: String = "", _ modifiers: NSEvent.ModifierFlags = .command,
        values: String = ""
    ) -> NSMenuItem {
        let item = NSMenuItem(title: text(key, values), action: action, keyEquivalent: shortcut)
        item.keyEquivalentModifierMask = modifiers
        return item
    }

    private static func app() -> NSMenu {
        let name = appName()
        let menu = NSMenu(title: name)
        menu.items = [
            item("app.menu.about", #selector(NSApplication.orderFrontStandardAboutPanel(_:)), values: name),
            item("app.menu.licenses", #selector(AppDelegate.showLicenses)),
            item("app.menu.command-line", #selector(AppDelegate.installCommandLine)),
            .separator(),
            item("app.menu.services", nil),
            .separator(),
            item("app.menu.hide", #selector(NSApplication.hide(_:)), "h", values: name),
            item("app.menu.hide-others", #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]),
            item("app.menu.show-all", #selector(NSApplication.unhideAllApplications(_:))),
            .separator(),
            item("app.menu.quit", #selector(NSApplication.terminate(_:)), "q", values: name),
        ]
        let services = NSMenu()
        menu.items[4].submenu = services
        NSApp.servicesMenu = services
        return menu
    }

    private static func file() -> NSMenu {
        let menu = NSMenu(title: text("app.menu.file"))
        menu.items = [
            item("app.menu.new-window", #selector(AppDelegate.newWindow), "n"),
            item("app.menu.add-files", #selector(MainWindowController.addFiles), "o"),
            .separator(),
            item("app.menu.open", #selector(MainWindowController.openDocuments), "\u{F701}"),
            item("app.menu.reveal", #selector(MainWindowController.revealDocuments), "r", [.command, .shift]),
            .separator(),
            item("app.menu.close", #selector(NSWindow.performClose(_:)), "w"),
        ]
        return menu
    }

    private static func edit() -> NSMenu {
        let menu = NSMenu(title: text("app.menu.edit"))
        menu.items = [
            item("app.menu.undo", Selector(("undo:")), "z"),
            item("app.menu.redo", Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            item("app.menu.cut", #selector(NSText.cut(_:)), "x"),
            item("app.menu.copy", #selector(NSText.copy(_:)), "c"),
            item("app.menu.paste", #selector(NSText.paste(_:)), "v"),
            item("app.menu.remove", #selector(NSText.delete(_:)), "\u{8}"),
            item("app.menu.select-all", #selector(NSText.selectAll(_:)), "a"),
            .separator(),
            item("app.action.earlier", #selector(MainWindowController.moveEarlier), "\u{F702}", [.command, .option]),
            item("app.action.later", #selector(MainWindowController.moveLater), "\u{F703}", [.command, .option]),
        ]
        return menu
    }

    private static func pages() -> NSMenu {
        let menu = NSMenu(title: text("app.group.pages"))
        menu.items = [
            item("app.pages.rotate-left", #selector(MainWindowController.rotatePagesLeft), "l"),
            item("app.pages.rotate-right", #selector(MainWindowController.rotatePagesRight), "r"),
            item("app.pages.duplicate", #selector(MainWindowController.duplicatePages), "d"),
            item("app.pages.insert", #selector(MainWindowController.insertPages), "i", [.command, .shift]),
            .separator(),
            item("app.pages.divide", #selector(MainWindowController.dividePages), "k"),
            item("app.pages.reset", #selector(MainWindowController.resetPages)),
            .separator(),
            item("app.menu.zoom-in", #selector(MainWindowController.zoomIn), "+"),
            item("app.menu.zoom-out", #selector(MainWindowController.zoomOut), "-"),
        ]
        return menu
    }

    private static func tools() -> NSMenu {
        let menu = NSMenu(title: text("app.tools"))
        menu.addItem(item("app.menu.find-tool", #selector(MainWindowController.findTool), "f"))
        menu.addItem(item("app.menu.back", #selector(MainWindowController.goBack), "["))
        menu.addItem(.separator())
        let shortcuts = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]
        for (index, tool) in Catalogue.tools.enumerated() {
            let item = NSMenuItem(
                title: tool.name, action: #selector(MainWindowController.chooseTool),
                keyEquivalent: index < shortcuts.count ? shortcuts[index] : "")
            item.representedObject = tool.id
            item.toolTip = tool.description
            menu.addItem(item)
        }
        menu.addItem(.separator())
        menu.addItem(item("app.menu.start", #selector(MainWindowController.start), "\r"))
        menu.addItem(item("app.menu.stop", #selector(MainWindowController.stop), "."))
        return menu
    }

    private static func window() -> NSMenu {
        let menu = NSMenu(title: text("app.menu.window"))
        menu.items = [
            item("app.menu.minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
            item("app.menu.zoom", #selector(NSWindow.performZoom(_:))),
            item("app.menu.full-screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ]
        NSApp.windowsMenu = menu
        return menu
    }
}
