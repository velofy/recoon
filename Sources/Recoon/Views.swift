import AVKit
import RecoonKit
import SwiftUI

let recordRed = Color(red: 1, green: 0.231, blue: 0.188)

struct ControlView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 10) {
                Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Recoon").font(.title3.weight(.semibold))
                    Text("Your screen, with you in the corner").font(.callout).foregroundStyle(.secondary)
                }
            }

            if !missing.isEmpty { access }

            VStack(spacing: 0) {
                row("display", "Screen") {
                    Picker("", selection: $model.displayID) {
                        ForEach(model.displays) { Text($0.name).tag($0.id) }
                    }
                }
                Divider()
                row("web.camera", "Camera", isOn: $model.cameraOn) {
                    Picker("", selection: $model.cameraID) {
                        ForEach(model.cameras, id: \.uniqueID) { Text($0.localizedName).tag($0.uniqueID) }
                    }.disabled(!model.cameraOn)
                }
                if model.cameraOn {
                    HStack {
                        Picker("Size", selection: $model.cameraSize) {
                            ForEach(CameraSize.allCases) { Text($0.rawValue).tag($0) }
                        }.pickerStyle(.segmented).fixedSize()
                        Spacer()
                        Toggle("Mirror", isOn: $model.mirrored).toggleStyle(.checkbox)
                    }
                    .font(.callout).padding(.leading, 30).padding(.bottom, 10)
                }
                Divider()
                row("mic", "Microphone", isOn: $model.microphoneOn) {
                    Picker("", selection: $model.microphoneID) {
                        ForEach(model.microphones, id: \.uniqueID) { Text($0.localizedName).tag($0.uniqueID) }
                    }.disabled(!model.microphoneOn)
                }
                Divider()
                row("speaker.wave.2", "Computer sound", isOn: $model.systemAudio) { EmptyView() }
                Divider()
                row("film", "Frame rate") {
                    Picker("", selection: $model.fps) {
                        Text("60 fps").tag(60)
                        Text("30 fps").tag(30)
                    }
                }
            }
            .padding(.horizontal, 12)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))

            if let problem = model.problem {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .font(.callout).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }

            Button { model.toggle() } label: {
                HStack(spacing: 8) {
                    Circle().fill(.white).frame(width: 10, height: 10)
                    Text(model.phase == .saving ? "Saving" : "Record").fontWeight(.semibold)
                    Text("⌃⌥R").opacity(0.8)
                }
                .foregroundStyle(.white).frame(maxWidth: .infinity).frame(height: 40)
                .background(recordRed, in: .rect(cornerRadius: 10)).contentShape(.rect)
            }
            .buttonStyle(.plain).keyboardShortcut(.defaultAction).disabled(model.phase != .idle)

            if !model.recent.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Recent").font(.callout.weight(.medium)).foregroundStyle(.secondary)
                        Spacer()
                        Button("Open folder") { NSWorkspace.shared.open(AppModel.folder) }.buttonStyle(.link).font(.callout)
                    }
                    ForEach(model.recent, id: \.self) { url in
                        Button { NSWorkspace.shared.open(url) } label: {
                            Label(url.deletingPathExtension().lastPathComponent, systemImage: "play.rectangle").lineLimit(1)
                        }.buttonStyle(.plain).font(.callout)
                    }
                }
            }
        }
        .padding(.horizontal, 18).padding(.bottom, 18).padding(.top, 4)
        .frame(width: 380)
    }

    private struct Missing: Identifiable { let id: String; let why: String; let allow: () -> Void }

    private var missing: [Missing] {
        var m: [Missing] = []
        if !model.screenAllowed { m.append(.init(id: "Screen recording", why: "Needed to record. Reopen Recoon after you allow it.") { model.allowScreen() }) }
        if model.cameraOn, !model.cameraAllowed { m.append(.init(id: "Camera", why: "Puts you in the corner.") { model.allow(.video) }) }
        if model.microphoneOn, !model.microphoneAllowed { m.append(.init(id: "Microphone", why: "Records your voice.") { model.allow(.audio) }) }
        return m
    }

    private var access: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(missing) { item in
                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(item.id).fontWeight(.medium)
                        Text(item.why).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer()
                    Button("Allow", action: item.allow)
                }
            }
        }
        .padding(12).background(.yellow.opacity(0.14), in: .rect(cornerRadius: 10))
    }

    private func row<C: View>(_ icon: String, _ title: String, isOn: Binding<Bool>? = nil, @ViewBuilder control: () -> C) -> some View {
        HStack(spacing: 8) {
            Image(systemName: icon).foregroundStyle(.secondary).frame(width: 22)
            Text(title)
            Spacer(minLength: 8)
            control().labelsHidden().frame(maxWidth: 170, alignment: .trailing)
            if let isOn { Toggle(title, isOn: isOn).labelsHidden().toggleStyle(.switch).controlSize(.mini) }
        }
        .frame(height: 42)
    }
}

/// The small bar on screen while recording. It is not in the video.
struct BarView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        HStack(spacing: 14) {
            HStack(spacing: 7) {
                Circle().fill(model.phase == .paused ? Color.secondary : recordRed).frame(width: 9, height: 9)
                Text(model.phase == .saving ? "Saving" : clock(model.elapsed)).monospacedDigit().frame(minWidth: 44, alignment: .leading)
            }
            Button { model.togglePause() } label: { Image(systemName: model.phase == .paused ? "play.fill" : "pause.fill") }
                .help(model.phase == .paused ? "Resume (⌃⌥P)" : "Pause (⌃⌥P)")
            Button { model.toggle() } label: { Image(systemName: "stop.fill").foregroundStyle(recordRed) }
                .help("Stop and save (⌃⌥R)")
            Button { Task { await model.stop(discard: true) } } label: { Image(systemName: "trash") }
                .help("Stop and move to the Trash")
        }
        .buttonStyle(.plain).font(.system(size: 14, weight: .medium))
        .disabled(model.phase == .saving)
        .padding(.horizontal, 16).frame(height: 40)
        .background(.regularMaterial, in: .capsule)
        .overlay(Capsule().strokeBorder(.primary.opacity(0.12)))
        .padding(12)
    }
}

struct CountdownView: View {
    let number: Int
    var body: some View {
        Text("\(number)").font(.system(size: 96, weight: .semibold, design: .rounded)).foregroundStyle(.white)
            .frame(width: 180, height: 180).background(.black.opacity(0.72), in: .circle)
    }
}

private final class Flag: ObservableObject { @Published var on = false }

struct FinishedView: View {
    let result: RecordingResult
    let player: AVPlayer
    let onTrash: () -> Void
    @StateObject private var copied = Flag()

    var body: some View {
        VStack(spacing: 0) {
            PlayerView(player: player)
                .aspectRatio(CGFloat(result.width) / CGFloat(result.height), contentMode: .fit)
                .frame(minWidth: 640)
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(result.url.deletingPathExtension().lastPathComponent).fontWeight(.medium)
                    Text("\(clock(result.duration)), \(result.width) × \(result.height), \(size)").font(.callout).foregroundStyle(.secondary)
                }
                Spacer()
                Button("Move to Trash", action: onTrash)
                Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([result.url]) }
                Button(copied.on ? "Copied" : "Copy file") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.writeObjects([result.url as NSURL])
                    copied.on = true
                }
                .buttonStyle(.borderedProminent).help("Paste it into Slack, Mail or Messages")
            }
            .padding(14)
        }
    }

    private var size: String {
        let bytes = (try? result.url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }
}

private struct PlayerView: NSViewRepresentable {
    let player: AVPlayer
    func makeNSView(context: Context) -> AVPlayerView {
        let v = AVPlayerView()
        v.player = player
        v.controlsStyle = .floating
        return v
    }
    func updateNSView(_ view: AVPlayerView, context: Context) {}
}
