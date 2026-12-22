import AppKit
import AVFoundation
import Carbon.HIToolbox
import RecoonKit
import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuDelegate {
    private var model: AppModel!
    private var window: NSWindow!
    private var bar: NSPanel!
    private var countdown: NSPanel!
    private var finished: NSWindow?
    private var player: AVPlayer?
    private var status: NSStatusItem!
    private var timer: Timer?

    func applicationDidFinishLaunching(_ note: Notification) {
        model = AppModel()
        makeMenu()

        window = NSWindow(contentRect: .zero, styleMask: [.titled, .closable, .miniaturizable, .fullSizeContentView],
                          backing: .buffered, defer: false)
        window.title = "Recoon"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isReleasedWhenClosed = false
        window.contentViewController = NSHostingController(rootView: ControlView(model: model))
        window.center()
        bar = overlay(NSHostingController(rootView: BarView(model: model)))
        countdown = overlay(NSHostingController(rootView: CountdownView(number: 3)))
        countdown.ignoresMouseEvents = true

        status = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        let glyph = Bundle.main.image(forResource: "MenuBar")
        glyph?.isTemplate = true
        glyph?.size = NSSize(width: 18, height: 18)
        status.button?.image = glyph ?? NSImage(systemSymbolName: "record.circle", accessibilityDescription: "Recoon")
        status.button?.imagePosition = .imageLeading
        status.menu = NSMenu()
        status.menu?.delegate = self

        model.onPhase = { [weak self] in self?.phaseChanged($0) }
        model.onFinished = { [weak self] in self?.showFinished($0) }
        HotKeys.register(id: 1, key: kVK_ANSI_R) { [weak self] in self?.model.toggle() }
        HotKeys.register(id: 2, key: kVK_ANSI_P) { [weak self] in self?.model.togglePause() }
        showMain()
    }

    private func overlay(_ content: NSViewController) -> NSPanel {
        let p = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.contentViewController = content
        p.level = .statusBar
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        p.backgroundColor = .clear
        p.isOpaque = false
        p.hasShadow = false
        p.hidesOnDeactivate = false
        p.isReleasedWhenClosed = false
        p.isMovableByWindowBackground = true
        return p
    }

    @objc func showMain() {
        model.refresh()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    private func phaseChanged(_ phase: AppModel.Phase) {
        let screen = model.screen.visibleFrame
        if case .countdown(let n) = phase {
            window.orderOut(nil)
            finished?.close()
            countdown.contentViewController = NSHostingController(rootView: CountdownView(number: n))
            countdown.setContentSize(NSSize(width: 180, height: 180))
            countdown.setFrameOrigin(NSPoint(x: screen.midX - 90, y: screen.midY - 90))
            countdown.orderFrontRegardless()
        } else {
            countdown.orderOut(nil)
        }

        if phase == .recording, !bar.isVisible {
            bar.layoutIfNeeded()
            let s = bar.contentViewController!.view.fittingSize
            bar.setFrame(NSRect(x: screen.midX - s.width / 2, y: screen.minY + 12, width: s.width, height: s.height), display: true)
            bar.orderFrontRegardless()
        }
        if phase == .idle {
            bar.orderOut(nil)
            if finished?.isVisible != true { showMain() }
        }

        timer?.invalidate()
        status.button?.title = ""
        if phase.isLive {
            let update = { [weak self] in
                guard let self else { return }
                self.status.button?.title = " " + clock(self.model.elapsed)
            }
            update()
            timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { _ in Task { @MainActor in update() } }
        }
    }

    private func showFinished(_ result: RecordingResult) {
        finished?.close()
        let player = AVPlayer(url: result.url)
        self.player = player
        let w = NSWindow(contentRect: .zero, styleMask: [.titled, .closable, .miniaturizable, .resizable],
                         backing: .buffered, defer: false)
        w.title = "Recoon"
        w.isReleasedWhenClosed = false
        w.delegate = self
        w.contentViewController = NSHostingController(rootView: FinishedView(result: result, player: player) { [weak self, weak w] in
            player.replaceCurrentItem(with: nil)
            try? FileManager.default.trashItem(at: result.url, resultingItemURL: nil)
            w?.close()
            self?.showMain()
        })
        let width = min(960, model.screen.visibleFrame.width * 0.7)
        w.setContentSize(NSSize(width: width, height: width * CGFloat(result.height) / CGFloat(result.width) + 62))
        w.center()
        finished = w
        w.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func windowWillClose(_ note: Notification) {
        guard let w = note.object as? NSWindow, w === finished else { return }
        finished = nil
        player?.pause()
        player = nil
        if model.phase == .idle { showMain() }
    }

    func applicationShouldHandleReopen(_ app: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if model.phase == .idle { showMain() }
        return true
    }

    /// Quitting while recording saves the video first.
    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply {
        guard model.phase.isLive else { return .terminateNow }
        Task {
            await model.stop()
            app.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    // MARK: Menus

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let live = model.phase.isLive
        add(menu, live ? "Stop and Save" : "Record", "r", #selector(toggle))
        if live { add(menu, model.phase == .paused ? "Resume" : "Pause", "p", #selector(pause)) }
        menu.addItem(.separator())
        if !live { add(menu, "Open Recoon", "", #selector(showMain)) }
        add(menu, "Open Recordings Folder", "", #selector(openFolder))
        menu.addItem(.separator())
        menu.addItem(withTitle: "Quit Recoon", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")
    }

    private func add(_ menu: NSMenu, _ title: String, _ key: String, _ action: Selector) {
        let item = menu.addItem(withTitle: title, action: action, keyEquivalent: key)
        item.keyEquivalentModifierMask = [.control, .option]
        item.target = self
    }

    @objc private func toggle() { model.toggle() }
    @objc private func pause() { model.togglePause() }
    @objc private func openFolder() {
        try? FileManager.default.createDirectory(at: AppModel.folder, withIntermediateDirectories: true)
        NSWorkspace.shared.open(AppModel.folder)
    }

    private func makeMenu() {
        let main = NSMenu()
        let app = NSMenu()
        app.addItem(withTitle: "About Recoon", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(.separator())
        app.addItem(withTitle: "Hide Recoon", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: "Quit Recoon", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let windows = NSMenu(title: "Window")
        windows.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        windows.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        for menu in [app, windows] {
            let item = NSMenuItem()
            item.submenu = menu
            main.addItem(item)
        }
        NSApp.mainMenu = main
    }
}

/// System-wide shortcuts with control and option. They need no permission.
@MainActor
enum HotKeys {
    private static var actions: [UInt32: () -> Void] = [:]
    private static var installed = false

    static func register(id: UInt32, key: Int, action: @escaping () -> Void) {
        if !installed {
            installed = true
            var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
            InstallEventHandler(GetApplicationEventTarget(), { _, event, _ in
                var hotKey = EventHotKeyID()
                GetEventParameter(event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
                                  MemoryLayout<EventHotKeyID>.size, nil, &hotKey)
                let id = hotKey.id
                Task { @MainActor in HotKeys.actions[id]?() }
                return noErr
            }, 1, &spec, nil, nil)
        }
        actions[id] = action
        var ref: EventHotKeyRef?
        RegisterEventHotKey(UInt32(key), UInt32(controlKey | optionKey),
                            EventHotKeyID(signature: 0x52434F4E, id: id), GetApplicationEventTarget(), 0, &ref)
    }
}

let app = NSApplication.shared
let delegate = MainActor.assumeIsolated { AppDelegate() }
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
