import Foundation

extension UndoManager {
    /// By default everything registered before the next event is one step, but what ends in the background, such
    /// as reading a folder, comes without an event: the next thing done by the person would be undone with it.
    static func oneChangeAtATime() -> UndoManager {
        let manager = UndoManager()
        manager.groupsByEvent = false
        return manager
    }

    /// Registers one step.
    @MainActor
    func register<Target: AnyObject>(
        _ name: String, on target: Target, _ run: @escaping @MainActor (Target) -> Void
    ) {
        beginUndoGrouping()
        registerUndo(withTarget: target) { target in MainActor.assumeIsolated { run(target) } }
        setActionName(name)
        endUndoGrouping()
    }
}
