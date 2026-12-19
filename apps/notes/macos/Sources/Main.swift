// Agentum Notes for macOS: Agentum's Notes app for the Mac, plus a floating
// Markdown Quick Note on Cmd+Shift+'. It uses the same window.webkit.messageHandlers.bridge
// protocol as the Linux host, so both platforms run the editor from
// agentum/plugins/floatnote/web unchanged: web/notes.html in the Notes window,
// web/index.html in the floating panel.

import Cocoa
import WebKit
import Carbon
import CryptoKit
import Security
import LocalAuthentication

// MARK: - Paths

let home = FileManager.default.homeDirectoryForCurrentUser
// device.json is shared with Agentum's Floatnote, so it stays in its folder.
let configDir = home.appendingPathComponent("Library/Application Support/dev.agentum.floatnote", isDirectory: true)
let deviceFile = configDir.appendingPathComponent("device.json")
let appDir = home.appendingPathComponent("Library/Application Support/dev.agentum.notes", isDirectory: true)
let syncFile = appDir.appendingPathComponent("sync.json")
let legacyConfigDir = home.appendingPathComponent("Library/Application Support/floatnote", isDirectory: true)
let legacyStateFile = home.appendingPathComponent(".local/state/floatnote/state.json")
let loginLabel = "dev.agentum.notes"
let loginItem = home.appendingPathComponent("Library/LaunchAgents/\(loginLabel).plist")
let notesFrameName = "AgentumNotes"

struct HubConfig {
    let origin: URL
    let key: String
    let ca: URL?
}

struct DeviceConfig {
    let notesDir: URL?
    let hub: HubConfig?
}

func readJSON(_ url: URL) -> [String: Any]? {
    guard let data = try? Data(contentsOf: url),
          let object = try? JSONSerialization.jsonObject(with: data),
          let dict = object as? [String: Any] else { return nil }
    return dict
}

func loadDevice() -> DeviceConfig {
    guard let data = try? Data(contentsOf: deviceFile),
          let object = try? JSONSerialization.jsonObject(with: data),
          let dict = object as? [String: Any] else {
        return DeviceConfig(notesDir: nil, hub: nil)
    }
    let notes = (dict["notes_dir"] as? String).map {
        URL(fileURLWithPath: ($0 as NSString).expandingTildeInPath).standardizedFileURL
    }
    var hub: HubConfig?
    if let raw = dict["hub"] as? [String: Any],
       let origin = (raw["origin"] as? String).flatMap(URL.init(string:)),
       let key = raw["key"] as? String,
       !key.isEmpty,
       origin.scheme?.lowercased() == "https" {
        let ca = (raw["ca"] as? String).map { URL(fileURLWithPath: ($0 as NSString).expandingTildeInPath) }
        hub = HubConfig(origin: origin, key: key, ca: ca)
    }
    return DeviceConfig(notesDir: notes, hub: hub)
}

let device = loadDevice()

/// Agentum's "Open desktop app" opens `agentum-notes://open?origin=…&ticket=…`.
let linkScheme = "agentum-notes"

/// An origin as a browser writes it (`location.origin`): scheme://host, and the port unless it's the default.
func webOrigin(_ url: URL) -> String? {
    guard let scheme = url.scheme?.lowercased(), let host = url.host?.lowercased(), !host.isEmpty else { return nil }
    let defaultPort = ["https": 443, "http": 80][scheme]
    let port = url.port.flatMap { $0 == defaultPort ? nil : $0 }
    return "\(scheme)://\(host)" + (port.map { ":\($0)" } ?? "")
}

/// The launch ticket in an `agentum-notes://open` link, when the page that sent it is this app's
/// hub: the confirmation carries the device key, so it only ever goes there.
func launchTicket(_ link: URL, hub: HubConfig?) -> String? {
    guard link.scheme?.lowercased() == linkScheme, link.host == "open", let hub,
          let items = URLComponents(url: link, resolvingAgainstBaseURL: false)?.queryItems,
          let origin = items.first(where: { $0.name == "origin" })?.value.flatMap(URL.init(string:)),
          let ticket = items.first(where: { $0.name == "ticket" })?.value,
          ticket.count == 32, ticket.allSatisfy(\.isHexDigit),
          let hubOrigin = webOrigin(hub.origin), webOrigin(origin) == hubOrigin else { return nil }
    return ticket
}

let notesDir: URL = {
    for key in ["AGENTUM_NOTES_DIR", "MOTE_DIR", "FLOATNOTE_DIR"] {
        if let path = ProcessInfo.processInfo.environment[key], !path.isEmpty {
            return URL(fileURLWithPath: (path as NSString).expandingTildeInPath).standardizedFileURL
        }
    }
    if let dir = device.notesDir { return dir }
    return home.appendingPathComponent("Documents/Notes", isDirectory: true)
}()

let stateFile = appDir.appendingPathComponent("state.json")

struct FloatnoteError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

// MARK: - Note ids and text (mirrors floatnote/floatnote/app.py)

let idRegex = try! NSRegularExpression(pattern: #"^[A-Za-z0-9._ -]+$"#)

func validID(_ id: String) -> Bool {
    guard !id.isEmpty, !id.hasPrefix(".") else { return false }
    return idRegex.firstMatch(in: id, range: NSRange(id.startIndex..<id.endIndex, in: id)) != nil
}

func notePath(_ id: String) throws -> URL {
    guard validID(id) else { throw FloatnoteError("bad note id: \(id)") }
    return notesDir.appendingPathComponent("\(id).md")
}

let leadRegex = try! NSRegularExpression(pattern: #"^\s*(#{1,6}\s+|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+|>\s*)"#)
let markRegex = try! NSRegularExpression(pattern: #"[*_~`]"#)

func replacing(_ re: NSRegularExpression, in s: String, with template: String) -> String {
    re.stringByReplacingMatches(in: s, range: NSRange(s.startIndex..<s.endIndex, in: s), withTemplate: template)
}

func titleOf(_ text: String) -> String {
    for raw in text.components(separatedBy: .newlines) {
        var line = replacing(leadRegex, in: raw, with: "")
        line = replacing(markRegex, in: line, with: "")
        line = line.trimmingCharacters(in: .whitespacesAndNewlines)
        if !line.isEmpty { return String(line.prefix(120)) }
    }
    return ""
}

func subtitleOf(_ text: String) -> String {
    var seen = false
    for line in text.components(separatedBy: .newlines) {
        if line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { continue }
        if seen { return titleOf(line) }
        seen = true
    }
    return ""
}

// MARK: - Storage (mirrors floatnote/floatnote/app.py)

func readText(_ url: URL) -> String {
    guard let data = try? Data(contentsOf: url) else { return "" }
    return String(decoding: data, as: UTF8.self)
}

func mtime(_ url: URL) -> Double {
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          let date = attrs[.modificationDate] as? Date else { return 0 }
    return date.timeIntervalSince1970
}

func sha256(_ md: String) -> String {
    SHA256.hash(data: Data(md.utf8)).map { String(format: "%02x", $0) }.joined()
}

func entry(_ url: URL) -> [String: Any]? {
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          let date = attrs[.modificationDate] as? Date else { return nil }
    let full = readText(url)
    let text = String(full.prefix(4000))
    return [
        "id": url.deletingPathExtension().lastPathComponent,
        "title": titleOf(text),
        "sub": subtitleOf(text),
        "body": text,
        "mtime": date.timeIntervalSince1970,
        "hash": sha256(full),
    ]
}

func listNotes() -> [[String: Any]] {
    let fm = FileManager.default
    try? fm.createDirectory(at: notesDir, withIntermediateDirectories: true)
    guard let names = try? fm.contentsOfDirectory(atPath: notesDir.path) else { return [] }
    var out: [[String: Any]] = []
    for name in names where name.hasSuffix(".md") && !name.hasPrefix(".") {
        let id = String(name.dropLast(3))
        guard validID(id) else { continue }
        if let e = entry(notesDir.appendingPathComponent(name)) { out.append(e) }
    }
    out.sort { ($0["mtime"] as? Double ?? 0) > ($1["mtime"] as? Double ?? 0) }
    return out
}

func readNote(_ id: String) throws -> [String: Any] {
    let p = try notePath(id)
    guard FileManager.default.fileExists(atPath: p.path) else {
        return ["id": id, "md": "", "mtime": 0.0, "hash": sha256("")]
    }
    let md = readText(p)
    return ["id": id, "md": md, "mtime": mtime(p), "hash": sha256(md)]
}

@discardableResult
func writeNote(_ id: String, _ md: String, base: Double? = nil) throws -> [String: Any] {
    let p = try notePath(id)
    try FileManager.default.createDirectory(at: p.deletingLastPathComponent(), withIntermediateDirectories: true)
    if let base {
        let current = try readNote(id)
        let currentMtime = current["mtime"] as? Double ?? 0
        if abs(currentMtime - base) > 0.000001 {
            return ["conflict": current]
        }
    }
    try Data(md.utf8).write(to: p, options: .atomic)
    return ["mtime": mtime(p)]
}

func conflictNote(_ id: String, _ md: String) throws -> String {
    let df = DateFormatter()
    df.locale = Locale(identifier: "en_US_POSIX")
    df.dateFormat = "yyyy-MM-dd HH.mm.ss"
    let base = String("\(id) conflict \(df.string(from: Date()))".prefix(190))
    var copy = base
    var n = 2
    while FileManager.default.fileExists(atPath: try notePath(copy).path) {
        copy = "\(base) \(n)"
        n += 1
    }
    _ = try writeNote(copy, md)
    return copy
}

func createNote() throws -> String {
    let fm = FileManager.default
    try fm.createDirectory(at: notesDir, withIntermediateDirectories: true)
    let df = DateFormatter()
    df.locale = Locale(identifier: "en_US_POSIX")
    df.dateFormat = "yyyy-MM-dd HH.mm.ss"
    let base = df.string(from: Date())
    var id = base
    var n = 1
    while fm.fileExists(atPath: try notePath(id).path) {
        n += 1
        id = "\(base) \(n)"
    }
    try Data().write(to: try notePath(id))
    return id
}

func deleteNote(_ id: String, base: Double? = nil) throws {
    let fm = FileManager.default
    let p = try notePath(id)
    guard fm.fileExists(atPath: p.path) else {
        if let base, abs(base) > 0.000001 { throw FloatnoteError("This note changed on another device.") }
        return
    }
    if let base, abs(mtime(p) - base) > 0.000001 {
        throw FloatnoteError("This note changed on another device.")
    }
    if readText(p).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        try fm.removeItem(at: p)
        return
    }
    let deletedDir = notesDir.appendingPathComponent(".deleted", isDirectory: true)
    try fm.createDirectory(at: deletedDir, withIntermediateDirectories: true)
    var dest = deletedDir.appendingPathComponent(p.lastPathComponent)
    var n = 1
    while fm.fileExists(atPath: dest.path) {
        n += 1
        dest = deletedDir.appendingPathComponent("\(p.deletingPathExtension().lastPathComponent) (\(n)).md")
    }
    try fm.moveItem(at: p, to: dest)
    try? fm.setAttributes([.modificationDate: Date()], ofItemAtPath: dest.path)
}

func listDeleted() -> [[String: Any]] {
    let fm = FileManager.default
    let deletedDir = notesDir.appendingPathComponent(".deleted", isDirectory: true)
    guard fm.fileExists(atPath: deletedDir.path),
          let names = try? fm.contentsOfDirectory(atPath: deletedDir.path) else { return [] }
    let cutoff = Date().timeIntervalSince1970 - 30 * 86_400
    var out: [[String: Any]] = []
    for name in names where name.hasSuffix(".md") && !name.hasPrefix(".") {
        let p = deletedDir.appendingPathComponent(name)
        if mtime(p) < cutoff {
            try? fm.removeItem(at: p)
            continue
        }
        if let e = entry(p) { out.append(e) }
    }
    out.sort { ($0["mtime"] as? Double ?? 0) > ($1["mtime"] as? Double ?? 0) }
    return out
}

func restoreNote(_ deletedID: String) throws -> String {
    guard validID(deletedID) else { throw FloatnoteError("bad id") }
    let fm = FileManager.default
    let src = notesDir.appendingPathComponent(".deleted", isDirectory: true)
        .appendingPathComponent("\(deletedID).md")
    guard fm.fileExists(atPath: src.path) else { throw FloatnoteError("no such deleted note") }
    var id = deletedID
    while fm.fileExists(atPath: try notePath(id).path) { id += " restored" }
    let dest = try notePath(id)
    try fm.moveItem(at: src, to: dest)
    try? fm.setAttributes([.modificationDate: Date()], ofItemAtPath: dest.path)
    return id
}

// MARK: - State

/// Before the rename to Agentum Notes the app was Mote (bundle id dev.agentum.mote): copy its
/// state, sync journal and Notes window frame over, once, only where the new one is missing.
func migrateFromMote() {
    let fm = FileManager.default
    let moves: [(URL, URL)] = [
        (configDir.appendingPathComponent("state.json"), stateFile),
        (configDir.appendingPathComponent("sync-mote.json"), syncFile),
    ]
    for (old, new) in moves where !fm.fileExists(atPath: new.path) && fm.fileExists(atPath: old.path) {
        do {
            try fm.createDirectory(at: new.deletingLastPathComponent(), withIntermediateDirectories: true)
            try fm.copyItem(at: old, to: new)
        } catch {
            NSLog("agentum-notes: could not copy \(old.path): \(error)")
        }
    }
    let frameKey = "NSWindow Frame \(notesFrameName)"
    if UserDefaults.standard.string(forKey: frameKey) == nil,
       let frame = UserDefaults(suiteName: "dev.agentum.mote")?.string(forKey: "NSWindow Frame MoteNotes") {
        UserDefaults.standard.set(frame, forKey: frameKey)
    }
}

func loadState() -> [String: Any] {
    for file in [stateFile, legacyConfigDir.appendingPathComponent("state.json"), legacyStateFile] {
        if let data = try? Data(contentsOf: file),
           let obj = try? JSONSerialization.jsonObject(with: data),
           let dict = obj as? [String: Any] {
            return dict
        }
    }
    return [:]
}

func saveState(_ state: [String: Any]) {
    do {
        try FileManager.default.createDirectory(at: stateFile.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        let data = try JSONSerialization.data(withJSONObject: state, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: stateFile, options: .atomic)
    } catch {
        NSLog("agentum-notes: could not save state: \(error)")
    }
}

func mergedState(_ patch: [String: Any]) -> [String: Any] {
    var state = loadState()
    for (key, value) in patch { state[key] = value }
    return state
}

func saveSync(_ value: Any) throws {
    let data = try JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
    try FileManager.default.createDirectory(at: syncFile.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: syncFile, options: .atomic)
}

/// The release this copy is (notes-<build>, written by CI into Resources). The background updater
/// replaces the app under a running copy; when this no longer matches the running one, the app
/// restarts into the new one once no window is open.
func installedRelease() -> String {
    guard let url = Bundle.main.resourceURL?.appendingPathComponent("release"),
          let text = try? String(contentsOf: url, encoding: .utf8) else { return "" }
    return text.trimmingCharacters(in: .whitespacesAndNewlines)
}

/// The Update button runs what the hourly updater runs (`sh -s notes --update`), now. The script is
/// saved first, so a failed download is an error and not an empty script that "succeeds".
let updateScript = [
    "f=$(mktemp) || exit 1",
    "curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh -o \"$f\" || { rm -f \"$f\"; echo \"Agentum apps install: couldn't reach GitHub\" >&2; exit 1; }",
    "sh \"$f\" notes --update; s=$?; rm -f \"$f\"; exit $s",
].joined(separator: "\n")

/// Installs the newest release if there is one, off the main thread. `installed` is what's on disk
/// after it (newer than `running` means: restart to use it).
func runUpdate(running: String, completion: @escaping (Bool, Any) -> Void) {
    DispatchQueue.global(qos: .userInitiated).async {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        process.arguments = ["-c", updateScript]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        do {
            try process.run()
        } catch {
            completion(false, "Couldn't start the updater: \(error.localizedDescription)")
            return
        }
        let output = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        process.waitUntilExit()
        if !output.isEmpty { NSLog("agentum-notes: update: \(output)") }
        guard process.terminationStatus == 0 else {
            var last = output.split(separator: "\n").last.map(String.init) ?? "the installer failed (\(process.terminationStatus))"
            if last.hasPrefix("Agentum apps install: ") { last.removeFirst("Agentum apps install: ".count) }
            while last.hasSuffix(".") { last.removeLast() }
            completion(false, last.prefix(1).uppercased() + last.dropFirst() + ".")
            return
        }
        completion(true, ["running": running, "installed": installedRelease()])
    }
}

func autostartEnabled() -> Bool {
    FileManager.default.fileExists(atPath: loginItem.path)
}

func runLaunchctl(_ arguments: [String]) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/bin/launchctl")
    process.arguments = arguments
    try? process.run()
    process.waitUntilExit()
}

func enableAutostart() throws {
    let executable = Bundle.main.executablePath ?? CommandLine.arguments[0]
    let plist: [String: Any] = [
        "Label": loginLabel,
        "ProgramArguments": [executable, "--hidden"],
        "RunAtLoad": true,
        "KeepAlive": false,
        "LimitLoadToSessionType": "Aqua",
        "ProcessType": "Interactive",
    ]
    let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
    try FileManager.default.createDirectory(at: loginItem.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: loginItem, options: .atomic)
    let uid = getuid()
    runLaunchctl(["bootout", "gui/\(uid)/\(loginLabel)"])
    runLaunchctl(["bootstrap", "gui/\(uid)", loginItem.path])
}

func disableAutostart() {
    let uid = getuid()
    runLaunchctl(["bootout", "gui/\(uid)/\(loginLabel)"])
    try? FileManager.default.removeItem(at: loginItem)
}

// MARK: - Theme (Circuit dark / light, plus Wrayth's kitty colours in dark mode)

enum AppearancePreference: String, CaseIterable {
    case system, light, dark

    var title: String {
        switch self {
        case .system: return "System"
        case .light: return "Light"
        case .dark: return "Dark"
        }
    }
}

let circuitDarkPalette: [String: String] = [
    "ground": "#0B0D10", "deep": "#05070A", "text": "#C9D1D9", "bright": "#E6EDF3",
    "dim": "#7D8894", "mute": "#56606B", "accent": "#FF3B45", "signal": "#4FC3C9",
    "alert": "#E8E03A", "hair": "#2A323C",
]

// Same roles as the Wrayth Circuit palette, inverted for a light desktop.
let circuitLightPalette: [String: String] = [
    "ground": "#F7F8FA", "deep": "#DDE3EA", "text": "#24292F", "bright": "#0B0D10",
    "dim": "#5B6673", "mute": "#8A94A1", "accent": "#D92D3A", "signal": "#0E8A94",
    "alert": "#9A7B00", "hair": "#D9DEE6",
]

let kittyKeys: [String: String] = [
    "background": "ground", "color0": "deep", "foreground": "text", "color15": "bright",
    "inactive_tab_foreground": "dim", "color8": "mute", "color1": "accent",
    "color2": "signal", "color3": "alert", "inactive_border_color": "hair",
]

func wraythOverrides(_ palette: inout [String: String]) {
    let file = home.appendingPathComponent(".config/kitty/wrayth-colors.conf")
    guard let text = try? String(contentsOf: file, encoding: .utf8) else { return }
    for line in text.components(separatedBy: .newlines) {
        let parts = line.split(whereSeparator: { $0 == " " || $0 == "\t" }).map(String.init)
        guard parts.count >= 2, let key = kittyKeys[parts[0]] else { continue }
        if parts[1].range(of: #"^#[0-9A-Fa-f]{6}$"#, options: .regularExpression) != nil {
            palette[key] = parts[1].uppercased()
        }
    }
}

func themePayload(dark: Bool) -> [String: Any] {
    var palette = dark ? circuitDarkPalette : circuitLightPalette
    if dark { wraythOverrides(&palette) }
    return ["colors": palette, "font": ["family": "JetBrains Mono", "px": 14.7]]
}

func darkOverrides() -> [String: String] {
    var colors: [String: String] = [:]
    wraythOverrides(&colors)
    return colors
}

func nsColor(_ hex: String) -> NSColor {
    var value = hex.trimmingCharacters(in: .whitespacesAndNewlines)
    if value.hasPrefix("#") { value.removeFirst() }
    guard value.count == 6, let rgb = UInt32(value, radix: 16) else { return .black }
    return NSColor(srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255.0,
                   green: CGFloat((rgb >> 8) & 0xFF) / 255.0,
                   blue: CGFloat(rgb & 0xFF) / 255.0,
                   alpha: 1)
}

// MARK: - JSON helpers

func jsonString(_ value: Any) -> String {
    if value is NSNull { return "null" }
    if let data = try? JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed]),
       let text = String(data: data, encoding: .utf8) {
        return text
    }
    return "null"
}

// MARK: - Bridge commands

/// The two web views: the floating quick note and the Notes window.
enum Surface: String, CaseIterable {
    case float, notes

    var page: String {
        switch self {
        case .float: return "index.html"
        case .notes: return "notes.html"
        }
    }
}

/// Only the bundled pages may load in a web view.
func allowedPage(_ url: URL) -> Bool {
    url.isFileURL && Surface.allCases.contains { url.path.hasSuffix("/web/\($0.page)") }
}

enum CommandDispatch {
    static func run(_ cmd: String, _ args: [String: Any], app: AppDelegate?,
                    from surface: Surface = .float) throws -> Any {
        switch cmd {
        case "ready":
            let state = loadState()
            return [
                "state": state,
                "notesDir": notesDir.path,
                "loginEnabled": autostartEnabled(),
                "appearance": (state["appearance"] as? String) ?? app?.appearancePref.rawValue ?? "system",
                "darkColors": darkOverrides(),
                "sync": "js",
            ]
        case "list":
            return listNotes()
        case "read":
            guard let id = args["id"] as? String else { throw FloatnoteError("missing id") }
            return try readNote(id)
        case "write":
            guard let id = args["id"] as? String, let md = args["md"] as? String else {
                throw FloatnoteError("missing id or md")
            }
            return try writeNote(id, md, base: (args["mtime"] as? NSNumber)?.doubleValue)
        case "create":
            return try createNote()
        case "delete":
            guard let id = args["id"] as? String else { throw FloatnoteError("missing id") }
            try deleteNote(id, base: (args["mtime"] as? NSNumber)?.doubleValue)
            return true
        case "state":
            if let patch = args["state"] as? [String: Any] {
                saveState(mergedState(patch))
                if let raw = patch["appearance"] as? String, let pref = AppearancePreference(rawValue: raw) {
                    app?.appearancePref = pref
                    app?.applyAppearance()
                }
            }
            return true
        case "deleted":
            return listDeleted()
        case "restore":
            guard let id = args["id"] as? String else { throw FloatnoteError("missing id") }
            return try restoreNote(id)
        case "zoom":
            if surface == .float { app?.setZoom((args["level"] as? NSNumber)?.doubleValue ?? 1) }
            return true
        case "copy":
            let pb = NSPasteboard.general
            pb.clearContents()
            pb.setString(args["text"] as? String ?? "", forType: .string)
            return true
        case "openFolder":
            try FileManager.default.createDirectory(at: notesDir, withIntermediateDirectories: true)
            NSWorkspace.shared.open(notesDir)
            return true
        case "openUrl":
            guard let raw = args["url"] as? String,
                  let url = URL(string: raw),
                  let scheme = url.scheme?.lowercased(),
                  ["http", "https", "mailto"].contains(scheme) else { return true }
            NSWorkspace.shared.open(url)
            return true
        case "hide":
            if surface == .notes { app?.hideNotes() } else { app?.hideWindow() }
            return true
        case "drag":
            if surface == .float { app?.dragWindow() }
            return true
        case "broadcast":
            guard let name = args["name"] as? String, !name.isEmpty else { throw FloatnoteError("missing name") }
            app?.broadcast(name, args["data"] ?? NSNull(), from: surface)
            return true
        case "showNotes":
            app?.showNotes()
            return true
        case "float":
            app?.showFloating(open: args["id"] ?? NSNull())
            return true
        case "quit":
            app?.quitApp()
            return true
        case "version":
            return ["running": app?.runningRelease ?? installedRelease(), "installed": installedRelease()]
        case "restart":
            // After this reply: the page has saved, and the reply must reach it before the quit.
            DispatchQueue.main.async { app?.restartIfUpdated(now: true) }
            return true
        case "enableAutostart":
            try enableAutostart()
            return true
        case "disableAutostart":
            disableAutostart()
            return true
        case "hub":
            return ["enabled": device.hub != nil, "origin": device.hub?.origin.absoluteString ?? ""]
        case "syncLoad":
            if let saved = readJSON(syncFile) { return saved }
            return NSNull()
        case "syncSave":
            guard let journal = args["journal"] else { throw FloatnoteError("missing journal") }
            try saveSync(journal)
            return true
        case "conflict":
            guard let id = args["id"] as? String, let md = args["md"] as? String else {
                throw FloatnoteError("missing id or md")
            }
            return try conflictNote(id, md)
        case "hash":
            return sha256(args["md"] as? String ?? "")
        // Locked notes (the shared editor's lock.js): Touch ID for the notes password.
        case "biometry":
            return NotesSecret.status()
        case "secretSet":
            guard let password = args["password"] as? String, !password.isEmpty else { throw FloatnoteError("missing password") }
            try NotesSecret.set(password)
            return true
        case "secretClear":
            NotesSecret.clear()
            return true
        case "look":
            // The page's background in Agentum's look, for the window behind it.
            guard let ground = args["ground"] as? String,
                  ground.range(of: #"^#[0-9A-Fa-f]{6}$"#, options: .regularExpression) != nil else {
                throw FloatnoteError("look needs a #rrggbb ground")
            }
            app?.setGround(ground)
            return true
        case "log":
            if let msg = args["msg"] { NSLog("agentum-notes[js]: \(msg)") }
            return true
        default:
            throw FloatnoteError("unknown command \(cmd)")
        }
    }
}

/// The notes password for locked notes, behind Touch ID. It's kept in the login Keychain; Touch ID
/// is asked for before it's handed back to the page. Reads never show a Keychain prompt: after an
/// update (a new signature) the read fails instead, the page asks for the password once, and
/// saves it again.
enum NotesSecret {
    static let service = "dev.agentum.notes.lock"
    static let account = "notes-password"

    static var base: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account]
    }

    static func biometryAvailable() -> Bool {
        var error: NSError?
        return LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
    }

    /// Whether a password is saved (attributes only: no prompt).
    static func stored() -> Bool {
        var query = base
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        return SecItemCopyMatching(query as CFDictionary, nil) == errSecSuccess
    }

    static func status() -> [String: Any] {
        let available = biometryAvailable()
        return ["available": available, "stored": available && stored()]
    }

    static func set(_ password: String) throws {
        clear()
        var item = base
        item[kSecValueData as String] = Data(password.utf8)
        item[kSecAttrLabel as String] = "Agentum Notes locked notes"
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlocked
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw FloatnoteError("couldn't save the password for Touch ID (\(status))") }
    }

    static func clear() {
        SecItemDelete(base as CFDictionary)
    }

    static func get(reason: String, completion: @escaping (Bool, Any) -> Void) {
        let context = LAContext()
        // The page has its own password field: no "Enter Password" button here.
        context.localizedFallbackTitle = ""
        context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) { ok, error in
            guard ok else {
                completion(false, error?.localizedDescription ?? "Touch ID didn't work.")
                return
            }
            var query = base
            query[kSecReturnData as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            query[kSecUseAuthenticationUI as String] = kSecUseAuthenticationUIFail
            var found: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &found)
            guard status == errSecSuccess, let data = found as? Data, let password = String(data: data, encoding: .utf8) else {
                completion(false, "Type the password once to use Touch ID again.")
                return
            }
            completion(true, password)
        }
    }
}

/// One per web view. WKUserContentController retains it; it holds the app
/// weakly, so there is no cycle. Replies go back to the web view it serves.
final class Bridge: NSObject, WKScriptMessageHandler {
    weak var app: AppDelegate?
    let surface: Surface

    init(app: AppDelegate, surface: Surface) {
        self.app = app
        self.surface = surface
        super.init()
    }

    func userContentController(_ userContentController: WKUserContentController,
                               didReceive message: WKScriptMessage) {
        guard let text = message.body as? String,
              let data = text.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data),
              let msg = obj as? [String: Any] else {
            NSLog("agentum-notes: bad bridge message")
            return
        }
        let id = (msg["id"] as? NSNumber)?.intValue
        let cmd = msg["cmd"] as? String ?? ""
        let args = msg["args"] as? [String: Any] ?? [:]
        let surface = self.surface
        if cmd == "hubFetch", let id, let app = self.app {
            app.hubFetch(args) { ok, out in
                DispatchQueue.main.async { app.resolve(id, ok: ok, out: out, to: surface) }
            }
            return
        }
        if cmd == "connect", let id, let app = self.app {
            app.connectHub(args) { ok, out in
                DispatchQueue.main.async {
                    app.resolve(id, ok: ok, out: out, to: surface)
                    // device.json is read at start: come back connected, in the Notes window.
                    if ok { DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { app.relaunch(showNotes: true, why: "connected to \(out)") } }
                }
            }
            return
        }
        if cmd == "update", let id, let app = self.app {
            runUpdate(running: app.runningRelease) { ok, out in
                DispatchQueue.main.async { app.resolve(id, ok: ok, out: out, to: surface) }
            }
            return
        }
        if cmd == "secretGet", let id, let app = self.app {
            let reason = (args["reason"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "open your locked notes"
            NotesSecret.get(reason: reason) { ok, out in
                DispatchQueue.main.async { app.resolve(id, ok: ok, out: out, to: surface) }
            }
            return
        }
        var ok = true
        var out: Any = NSNull()
        do {
            out = try CommandDispatch.run(cmd, args, app: app, from: surface)
        } catch {
            ok = false
            out = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
        }
        if let id { app?.resolve(id, ok: ok, out: out, to: surface) }
        if cmd == "ready" { app?.becameReady(surface) }
    }
}

// MARK: - Window

final class NotePanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

/// AppKit has no appearance-change notification; views get this callback.
final class AppearanceView: NSView {
    var onChange: (() -> Void)?

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        onChange?()
    }
}

// MARK: - App

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate {
    var panel: NotePanel!
    var webView: WKWebView!
    var notesWindow: NSWindow?
    var notesWebView: WKWebView?
    var statusItem: NSStatusItem!
    var hotKeyRef: EventHotKeyRef?
    var ready = false
    var notesReady = false
    var pendingFloat: [(String, Any)] = []
    var pendingNotes: [(String, Any)] = []
    var showWhenReady = false
    // The login item passes --hidden (--background from older installs).
    var startedHidden = CommandLine.arguments.contains("--hidden") || CommandLine.arguments.contains("--background")
    var geometryTimer: Timer?
    var appearancePref: AppearancePreference = .system
    var containerView: NSView!
    var appearanceMenu: NSMenu?
    var cardColor = NSColor(srgbRed: 35.0 / 255.0, green: 38.0 / 255.0, blue: 56.0 / 255.0, alpha: 1)
    /// The page's background in Agentum's look (the `look` command), kept across starts.
    var lookGround: String? = UserDefaults.standard.string(forKey: "agentumLookGround")
    var applyingAppearance = false
    let runningRelease = installedRelease()
    var updateTimer: Timer?
    var restarting = false
    /// Links that started the app: they arrive before applicationDidFinishLaunching.
    var pendingLinks: [URL] = []

    var appearanceValue: String { appearancePref.rawValue }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if let raw = ProcessInfo.processInfo.environment["AGENTUM_NOTES_APPEARANCE"] ?? ProcessInfo.processInfo.environment["FLOATNOTE_APPEARANCE"],
           let pref = AppearancePreference(rawValue: raw) {
            appearancePref = pref
        } else if let raw = loadState()["appearance"] as? String,
                  let pref = AppearancePreference(rawValue: raw) {
            appearancePref = pref
        }

        buildMainMenu()
        buildWindow()
        // The Notes page runs the hub sync, so it loads at launch even when its
        // window stays hidden.
        buildNotesWindow()
        buildStatusItem()
        registerHotKey()
        updateTimer = Timer.scheduledTimer(withTimeInterval: 300, repeats: true) { [weak self] _ in
            self?.restartIfUpdated()
        }
        NSLog("agentum-notes: launch release=\(runningRelease) hidden=\(startedHidden) appearance=\(appearancePref.rawValue) frame=\(panel.frame) visible=\(panel.isVisible)")
        // The floating panel starts hidden; the hotkey shows it. A normal launch
        // opens the Notes window, the login item (--hidden) and a link do not.
        if !startedHidden && pendingLinks.isEmpty { showNotes() }
        pendingLinks.forEach(openLink)
        pendingLinks = []
    }

    // MARK: Main menu

    func buildMainMenu() {
        let bar = NSMenu()
        func addMenu(_ title: String) -> NSMenu {
            let menu = NSMenu(title: title)
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            item.submenu = menu
            bar.addItem(item)
            return menu
        }

        let appMenu = addMenu("Agentum Notes")
        appMenu.addItem(NSMenuItem(title: "About Agentum Notes",
                                   action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
                                   keyEquivalent: ""))
        appMenu.addItem(.separator())
        appMenu.addItem(NSMenuItem(title: "Hide Agentum Notes", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h"))
        appMenu.addItem(.separator())
        appMenu.addItem(NSMenuItem(title: "Quit Agentum Notes", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))

        let fileMenu = addMenu("File")
        let newNote = NSMenuItem(title: "New Note", action: #selector(newNoteFromMenu(_:)), keyEquivalent: "n")
        newNote.target = self
        fileMenu.addItem(newNote)
        let close = NSMenuItem(title: "Close Window", action: #selector(closeWindowFromMenu(_:)), keyEquivalent: "w")
        close.target = self
        fileMenu.addItem(close)

        // Standard responder actions, so WKWebView gets the text editing keys.
        let editMenu = addMenu("Edit")
        editMenu.addItem(NSMenuItem(title: "Undo", action: NSSelectorFromString("undo:"), keyEquivalent: "z"))
        let redo = NSMenuItem(title: "Redo", action: NSSelectorFromString("redo:"), keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.command, .shift]
        editMenu.addItem(redo)
        editMenu.addItem(.separator())
        editMenu.addItem(NSMenuItem(title: "Cut", action: NSSelectorFromString("cut:"), keyEquivalent: "x"))
        editMenu.addItem(NSMenuItem(title: "Copy", action: NSSelectorFromString("copy:"), keyEquivalent: "c"))
        editMenu.addItem(NSMenuItem(title: "Paste", action: NSSelectorFromString("paste:"), keyEquivalent: "v"))
        editMenu.addItem(NSMenuItem(title: "Select All", action: NSSelectorFromString("selectAll:"), keyEquivalent: "a"))

        let windowMenu = addMenu("Window")
        windowMenu.addItem(NSMenuItem(title: "Minimize",
                                      action: #selector(NSWindow.performMiniaturize(_:)),
                                      keyEquivalent: "m"))
        windowMenu.addItem(.separator())
        let notes = NSMenuItem(title: "Notes", action: #selector(showNotesFromMenu), keyEquivalent: "0")
        notes.target = self
        windowMenu.addItem(notes)

        NSApp.mainMenu = bar
    }

    @objc func newNoteFromMenu(_ sender: Any?) {
        showNotes()
        emitWhenReady("new", [String: Any](), to: .notes)
    }

    @objc func closeWindowFromMenu(_ sender: Any?) {
        guard let window = NSApp.keyWindow else { return }
        if window === panel { hideWindow() } else { window.performClose(sender) }
    }

    @objc func showNotesFromMenu() { showNotes() }

    // MARK: Notes window

    func buildNotesWindow() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 680),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered,
                              defer: false)
        window.title = "Notes"
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.contentMinSize = NSSize(width: 640, height: 420)
        window.backgroundColor = cardColor
        window.center()
        _ = window.setFrameAutosaveName(notesFrameName)

        let config = WKWebViewConfiguration()
        let userContent = WKUserContentController()
        userContent.add(Bridge(app: self, surface: .notes), name: "bridge")
        config.userContentController = userContent

        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1000, height: 680), configuration: config)
        view.autoresizingMask = [.width, .height]
        view.navigationDelegate = self
        view.allowsBackForwardNavigationGestures = false
        view.underPageBackgroundColor = cardColor
        // Show the window colour, not white, until the page paints.
        view.setValue(false, forKey: "drawsBackground")
        window.contentView = view

        notesWindow = window
        notesWebView = view
        loadPage(.notes, into: view)
    }

    func showNotes() {
        if notesWindow == nil { buildNotesWindow() }
        if NSApp.isHidden { NSApp.unhide(nil) }
        NSApp.activate(ignoringOtherApps: true)
        notesWindow?.makeKeyAndOrderFront(nil)
    }

    func hideNotes() {
        notesWindow?.orderOut(nil)
        checkUpdateSoon()
    }

    // MARK: Updates

    /// After a hide: give the page a moment to save, then see whether an update is waiting.
    func checkUpdateSoon() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.restartIfUpdated() }
    }

    /// Restart into a newer release the updater installed, once no window is open (so nothing is
    /// mid-edit). The new copy starts hidden and waits for this one to quit (it holds the hotkey).
    /// `now` (the Update button's Restart): even with a window open, coming back in the Notes window.
    func restartIfUpdated(now: Bool = false) {
        let release = installedRelease()
        guard !release.isEmpty, release != runningRelease, !restarting else { return }
        let notesOpen = notesWindow?.isVisible == true
        guard now || (!panel.isVisible && !notesOpen) else { return }
        relaunch(showNotes: now && notesOpen, why: "into \(release) (was \(runningRelease))")
    }

    /// Start a new copy (it waits for this one to quit: it holds the hotkey), then quit.
    func relaunch(showNotes: Bool, why: String) {
        guard !restarting else { return }
        restarting = true
        NSLog("agentum-notes: restarting \(why)")
        saveGeometry()
        let config = NSWorkspace.OpenConfiguration()
        config.createsNewApplicationInstance = true
        config.activates = showNotes
        config.addsToRecentItems = false
        config.arguments = (showNotes ? [] : ["--hidden"]) + ["--after", String(getpid())]
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: config) { _, error in
            DispatchQueue.main.async {
                if let error = error {
                    NSLog("agentum-notes: couldn't restart: \(error.localizedDescription)")
                    self.restarting = false
                    return
                }
                NSApp.terminate(nil)
            }
        }
    }

    func loadPage(_ surface: Surface, into view: WKWebView) {
        guard let resourceURL = Bundle.main.resourceURL else {
            NSLog("agentum-notes: no resource URL")
            return
        }
        let page = resourceURL.appendingPathComponent("web/\(surface.page)")
        NSLog("agentum-notes: loading \(page.path)")
        view.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
    }

    func buildWindow() {
        var frame = NSRect(x: 0, y: 0, width: 440, height: 600)
        if let visible = NSScreen.main?.visibleFrame {
            frame = NSRect(x: visible.midX - 220, y: visible.midY - 300, width: 440, height: 600)
        }
        if let geo = loadState()["geometry"] as? [String: Any],
           let x = geo["x"] as? NSNumber, let y = geo["y"] as? NSNumber,
           let w = geo["w"] as? NSNumber, let h = geo["h"] as? NSNumber {
            frame = NSRect(x: x.doubleValue, y: y.doubleValue, width: w.doubleValue, height: h.doubleValue)
        }
        frame = clampToScreen(frame)

        panel = NotePanel(contentRect: frame,
                          styleMask: [.borderless, .fullSizeContentView],
                          backing: .buffered,
                          defer: false)
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isMovableByWindowBackground = true
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        panel.title = "Quick Note"

        let opaque = ProcessInfo.processInfo.environment["FLOATNOTE_OPAQUE"] == "1"
        cardColor = nsColor(selectedPalette()["ground"] ?? "#0B0D10")
        panel.isOpaque = opaque
        panel.backgroundColor = opaque ? cardColor : .clear

        let container = AppearanceView(frame: NSRect(x: 0, y: 0, width: frame.width, height: frame.height))
        container.wantsLayer = true
        container.layer?.backgroundColor = cardColor.cgColor
        container.layer?.cornerRadius = 12
        container.layer?.masksToBounds = true
        container.autoresizingMask = [.width, .height]
        container.onChange = { [weak self] in self?.systemAppearanceChanged() }
        panel.contentView = container
        containerView = container

        if ProcessInfo.processInfo.environment["FLOATNOTE_BLUR"] == "1" {
            let blur = NSVisualEffectView(frame: container.bounds)
            blur.material = .hudWindow
            blur.blendingMode = .behindWindow
            blur.state = .active
            blur.autoresizingMask = [.width, .height]
            container.addSubview(blur)
        }

        let config = WKWebViewConfiguration()
        let userContent = WKUserContentController()
        userContent.add(Bridge(app: self, surface: .float), name: "bridge")
        config.userContentController = userContent

        webView = WKWebView(frame: container.bounds, configuration: config)
        webView.autoresizingMask = [.width, .height]
        webView.navigationDelegate = self
        webView.allowsBackForwardNavigationGestures = false
        webView.underPageBackgroundColor = cardColor
        webView.setValue(true, forKey: "drawsBackground")
        container.addSubview(webView)

        loadPage(.float, into: webView)
        applyAppearance()
    }

    // MARK: Appearance

    func isDarkAppearance() -> Bool {
        switch appearancePref {
        case .light: return false
        case .dark: return true
        case .system:
            return NSApp.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        }
    }

    func selectedPalette() -> [String: String] {
        let dark = isDarkAppearance()
        var palette = dark ? circuitDarkPalette : circuitLightPalette
        if dark { wraythOverrides(&palette) }
        // Agentum's look: the colour the page said it paints ("look"); Glance's until it has.
        palette["ground"] = lookGround ?? (dark ? "#232638" : "#F4F5FA")
        return palette
    }

    /// The page's background (Agentum's look), kept for the next start.
    func setGround(_ hex: String) {
        guard hex != lookGround else { return }
        lookGround = hex
        UserDefaults.standard.set(hex, forKey: "agentumLookGround")
        applyCardColor()
    }

    func applyAppearance() {
        guard !applyingAppearance else { return }
        applyingAppearance = true
        defer { applyingAppearance = false }

        switch appearancePref {
        case .system: NSApp.appearance = nil
        case .light: NSApp.appearance = NSAppearance(named: .aqua)
        case .dark: NSApp.appearance = NSAppearance(named: .darkAqua)
        }

        applyCardColor()
        updateAppearanceMenu()

        let preferences: [String: Any] = ["appearance": appearancePref.rawValue, "state": loadState()]
        for surface in Surface.allCases where isReady(surface) {
            emit("preferences", preferences, to: surface)
        }
    }

    func applyCardColor() {
        cardColor = nsColor(selectedPalette()["ground"] ?? "#232638")
        containerView?.layer?.backgroundColor = cardColor.cgColor
        if panel != nil {
            let opaque = ProcessInfo.processInfo.environment["FLOATNOTE_OPAQUE"] == "1"
            panel.isOpaque = opaque
            panel.backgroundColor = opaque ? cardColor : .clear
        }
        webView?.underPageBackgroundColor = cardColor
        notesWindow?.backgroundColor = cardColor
        notesWebView?.underPageBackgroundColor = cardColor
    }

    func setAppearance(_ pref: AppearancePreference) {
        appearancePref = pref
        saveState(mergedState(["appearance": pref.rawValue]))
        applyAppearance()
    }

    func updateAppearanceMenu() {
        appearanceMenu?.items.forEach {
            $0.state = (($0.representedObject as? String) == appearancePref.rawValue) ? .on : .off
        }
    }

    func systemAppearanceChanged() {
        guard appearancePref == .system, !applyingAppearance else { return }
        applyAppearance()
    }

    @objc func setAppearanceFromMenu(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String,
              let pref = AppearancePreference(rawValue: raw) else { return }
        setAppearance(pref)
    }

    func clampToScreen(_ rect: NSRect) -> NSRect {
        let center = NSPoint(x: rect.midX, y: rect.midY)
        if NSScreen.screens.contains(where: { $0.frame.contains(center) }) { return rect }
        if let visible = NSScreen.main?.visibleFrame {
            return NSRect(x: visible.midX - rect.width / 2,
                          y: visible.midY - rect.height / 2,
                          width: rect.width, height: rect.height)
        }
        return rect
    }

    // MARK: Hotkey

    func registerHotKey() {
        var eventType = EventTypeSpec(eventClass: OSType(kEventClassKeyboard),
                                      eventKind: UInt32(kEventHotKeyPressed))
        let handler: EventHandlerUPP = { _, _, userData in
            guard let userData else { return OSStatus(eventNotHandledErr) }
            let app = Unmanaged<AppDelegate>.fromOpaque(userData).takeUnretainedValue()
            app.toggle()
            return noErr
        }
        InstallEventHandler(GetApplicationEventTarget(), handler, 1, &eventType,
                            Unmanaged.passUnretained(self).toOpaque(), nil)

        let hotKeyID = EventHotKeyID(signature: OSType(0x464C4E54), id: 1) // 'FLNT'
        let status = RegisterEventHotKey(UInt32(kVK_ANSI_Quote),
                                         UInt32(cmdKey | shiftKey),
                                         hotKeyID,
                                         GetApplicationEventTarget(),
                                         0,
                                         &hotKeyRef)
        NSLog("agentum-notes: hotkey status=\(status) registered=\(hotKeyRef != nil)")
    }

    // MARK: Status item

    func buildStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        if let button = statusItem.button {
            let image = NSImage(systemSymbolName: "note.text", accessibilityDescription: "Agentum Notes")
            image?.isTemplate = true
            button.image = image
        }
        let menu = NSMenu()
        let notes = NSMenuItem(title: "Open Notes", action: #selector(showNotesFromMenu), keyEquivalent: "")
        notes.target = self
        menu.addItem(notes)
        let show = NSMenuItem(title: "Show Quick Note", action: #selector(showFromMenu), keyEquivalent: "")
        show.target = self
        menu.addItem(show)
        let folder = NSMenuItem(title: "Open Notes Folder", action: #selector(openFolderFromMenu), keyEquivalent: "")
        folder.target = self
        menu.addItem(folder)

        let appearanceItem = NSMenuItem(title: "Appearance", action: nil, keyEquivalent: "")
        let appearanceSubmenu = NSMenu()
        for pref in AppearancePreference.allCases {
            let item = NSMenuItem(title: pref.title, action: #selector(setAppearanceFromMenu(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = pref.rawValue
            appearanceSubmenu.addItem(item)
        }
        appearanceItem.submenu = appearanceSubmenu
        appearanceMenu = appearanceSubmenu
        menu.addItem(appearanceItem)

        menu.addItem(.separator())
        let quit = NSMenuItem(title: "Quit Agentum Notes", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        menu.addItem(quit)
        statusItem.menu = menu
        updateAppearanceMenu()
    }

    @objc func showFromMenu() { showWindow() }

    @objc func openFolderFromMenu() {
        try? FileManager.default.createDirectory(at: notesDir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(notesDir)
    }

    // MARK: Show / hide

    func toggle() {
        NSLog("agentum-notes: toggle visible=\(panel.isVisible) key=\(panel.isKeyWindow) active=\(NSApp.isActive)")
        if panel.isVisible { hideWindow() } else { showWindow() }
    }

    func showWindow() {
        if !ready { showWhenReady = true }
        if NSApp.isHidden { NSApp.unhide(nil) }
        NSApp.activate(ignoringOtherApps: true)
        panel.makeKeyAndOrderFront(nil)
        panel.orderFrontRegardless()
        NSLog("agentum-notes: showWindow ready=\(ready) visible=\(panel.isVisible) activeSpace=\(panel.isOnActiveSpace) frame=\(panel.frame)")
        if ready { emit("shown", [:]) }
    }

    func hideWindow() {
        guard panel.isVisible else { return }
        NSLog("agentum-notes: hideWindow")
        saveGeometry()
        emit("hiding", [:])
        panel.orderOut(nil)
        checkUpdateSoon()
        // A regular app keeps focus with no window on screen; hand it back to the
        // app the quick note was called over, as the menu-bar app did.
        if notesWindow?.isVisible != true { NSApp.hide(nil) }
    }

    /// The `float` command: show the panel as the hotkey does, then open a note.
    func showFloating(open id: Any) {
        showWindow()
        let payload: [String: Any] = ["id": id]
        emitWhenReady("open", payload, to: .float)
    }

    /// Agentum's "Open desktop app": show the quick note, and tell the hub it opened so the page
    /// says so (only when the link came from this app's hub).
    func application(_ application: NSApplication, open urls: [URL]) {
        let links = urls.filter { $0.scheme?.lowercased() == linkScheme && $0.host == "open" }
        // A link that starts the app comes before applicationDidFinishLaunching, with no window yet.
        guard panel != nil else {
            pendingLinks += links
            return
        }
        links.forEach(openLink)
    }

    func openLink(_ url: URL) {
        NSLog("agentum-notes: opened from Agentum")
        showWindow()
        guard let ticket = launchTicket(url, hub: device.hub) else { return }
        hubFetch(["method": "POST", "path": "/api/floatnote-device/launch", "body": ["ticket": ticket]]) { ok, out in
            NSLog("agentum-notes: launch confirmed ok=\(ok) \(out)")
        }
    }

    func becameReady(_ surface: Surface) {
        if surface == .notes {
            notesReady = true
            NSLog("agentum-notes: notes ready")
            let pending = pendingNotes
            pendingNotes = []
            for (name, data) in pending { emit(name, data, to: .notes) }
            return
        }
        ready = true
        NSLog("agentum-notes: becameReady visible=\(panel.isVisible) activeSpace=\(panel.isOnActiveSpace)")
        if ProcessInfo.processInfo.environment["FLOATNOTE_DEBUG_THEME"] == "1" {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
                let js = """
                JSON.stringify({
                  appearance: "\(self.appearancePref.rawValue)",
                  dark: \(self.isDarkAppearance()),
                  appBg: getComputedStyle(document.getElementById("app")).backgroundColor,
                  bodyBg: getComputedStyle(document.body).backgroundColor,
                  ground: getComputedStyle(document.documentElement).getPropertyValue("--ground"),
                  deep: getComputedStyle(document.documentElement).getPropertyValue("--deep"),
                  text: getComputedStyle(document.documentElement).getPropertyValue("--text"),
                  bright: getComputedStyle(document.documentElement).getPropertyValue("--bright")
                })
                """
                self.webView.evaluateJavaScript(js) { result, error in
                    NSLog("agentum-notes: theme debug \(result ?? "nil") \(error?.localizedDescription ?? "")")
                }
            }
        }
        if showWhenReady {
            showWhenReady = false
            NSApp.activate(ignoringOtherApps: true)
            panel.makeKeyAndOrderFront(nil)
            panel.orderFrontRegardless()
            emit("shown", [:])
        }
        let pending = pendingFloat
        pendingFloat = []
        for (name, data) in pending { emit(name, data, to: .float) }
    }

    func dragWindow() {
        guard let event = NSApp.currentEvent else { return }
        // Swift does not import -performWindowDragWithEvent:, so call it directly.
        let selector = NSSelectorFromString("performWindowDragWithEvent:")
        if panel.responds(to: selector) {
            _ = panel.perform(selector, with: event)
        }
    }

    func setZoom(_ level: Double) {
        webView.pageZoom = CGFloat(max(0.5, min(2.5, level)))
    }

    // MARK: Geometry

    func saveGeometry() {
        guard panel != nil else { return }
        let frame = panel.frame
        saveState(mergedState([
            "geometry": ["x": frame.origin.x, "y": frame.origin.y,
                        "w": frame.width, "h": frame.height],
        ]))
    }

    func scheduleGeometrySave() {
        geometryTimer?.invalidate()
        geometryTimer = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { [weak self] _ in
            self?.saveGeometry()
        }
    }

    func windowDidMove(_ notification: Notification) { scheduleGeometrySave() }
    func windowDidResize(_ notification: Notification) { scheduleGeometrySave() }

    func applicationWillTerminate(_ notification: Notification) { saveGeometry() }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showNotes()
        return false
    }

    func quitApp() {
        saveGeometry()
        NSApp.terminate(nil)
    }

    func hubFetch(_ args: [String: Any], hub override: HubConfig? = nil, completion: @escaping (Bool, Any) -> Void) {
        guard let hub = override ?? device.hub else {
            completion(false, "Agentum Notes has no hub configured.")
            return
        }
        guard let method = (args["method"] as? String)?.uppercased(),
              ["GET", "PUT", "POST", "DELETE"].contains(method),
              let path = args["path"] as? String,
              path.hasPrefix("/api/floatnote-device/") else {
            completion(false, "Unsupported hub request.")
            return
        }
        let origin = hub.origin.absoluteString.hasSuffix("/")
            ? String(hub.origin.absoluteString.dropLast())
            : hub.origin.absoluteString
        guard var components = URLComponents(string: origin + path) else {
            completion(false, "The hub address is invalid.")
            return
        }
        if let query = args["query"] as? [String: Any], !query.isEmpty {
            components.queryItems = query.map { URLQueryItem(name: $0.key, value: String(describing: $0.value)) }
        }
        guard let url = components.url else {
            completion(false, "The hub address is invalid.")
            return
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(hub.key)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let body = args["body"], method != "GET", method != "DELETE" {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        let timeout = min(max((args["timeout"] as? NSNumber)?.doubleValue ?? 10, 1), 45)
        request.timeoutInterval = timeout
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = timeout
        configuration.timeoutIntervalForResource = timeout + 5
        let delegate = HubTrust(ca: hub.ca)
        let session = URLSession(configuration: configuration, delegate: delegate, delegateQueue: nil)
        session.dataTask(with: request) { data, response, error in
            defer { session.finishTasksAndInvalidate() }
            if let error {
                completion(false, error.localizedDescription)
                return
            }
            guard let http = response as? HTTPURLResponse else {
                completion(false, "The hub did not answer.")
                return
            }
            var body: Any = [:]
            if let data, !data.isEmpty {
                body = (try? JSONSerialization.jsonObject(with: data)) ?? String(decoding: data, as: UTF8.self)
            }
            completion(true, ["status": http.statusCode, "body": body])
        }.resume()
    }

    // MARK: JS -> native

    func target(_ surface: Surface) -> WKWebView? {
        switch surface {
        case .float: return webView
        case .notes: return notesWebView
        }
    }

    func isReady(_ surface: Surface) -> Bool {
        switch surface {
        case .float: return ready
        case .notes: return notesReady
        }
    }

    func resolve(_ id: Int, ok: Bool, out: Any, to surface: Surface) {
        let js = "window.__bridge && window.__bridge.resolve(\(id), \(ok ? "true" : "false"), \(jsonString(out)))"
        target(surface)?.evaluateJavaScript(js, completionHandler: nil)
    }

    func emit(_ name: String, _ data: Any, to surface: Surface = .float) {
        let js = "window.__bridge && window.__bridge.event(\(jsonString(name)), \(jsonString(data)))"
        target(surface)?.evaluateJavaScript(js, completionHandler: nil)
    }

    /// Emits now if that page is ready, otherwise once it calls `ready`.
    func emitWhenReady(_ name: String, _ data: Any, to surface: Surface) {
        if isReady(surface) {
            emit(name, data, to: surface)
        } else if surface == .notes {
            pendingNotes.append((name, data))
        } else {
            pendingFloat.append((name, data))
        }
    }

    /// The `broadcast` command: tell every other loaded page.
    func broadcast(_ name: String, _ data: Any, from surface: Surface) {
        for other in Surface.allCases where other != surface && isReady(other) {
            emit(name, data, to: other)
        }
    }

    // MARK: Navigation

    func webView(_ webView: WKWebView,
                 decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = navigationAction.request.url else { decisionHandler(.cancel); return }
        if url.isFileURL {
            decisionHandler(allowedPage(url) ? .allow : .cancel)
            return
        }
        if navigationAction.targetFrame == nil,
           let scheme = url.scheme?.lowercased(),
           ["http", "https", "mailto"].contains(scheme) {
            NSWorkspace.shared.open(url)
        }
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        NSLog("agentum-notes: web view loaded")
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        NSLog("agentum-notes: web view failed: \(error)")
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        NSLog("agentum-notes: provisional load failed: \(error)")
    }

    func webView(_ webView: WKWebView,
                 createWebViewWith configuration: WKWebViewConfiguration,
                 for navigationAction: WKNavigationAction,
                 windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = navigationAction.request.url,
           let scheme = url.scheme?.lowercased(),
           ["http", "https", "mailto"].contains(scheme) {
            NSWorkspace.shared.open(url)
        }
        return nil
    }
}


final class HubTrust: NSObject, URLSessionDelegate {
    private let anchor: SecCertificate?

    init(ca: URL?) {
        if let ca, let text = try? String(contentsOf: ca, encoding: .utf8) {
            let base64 = text
                .components(separatedBy: "-----")
                .filter { !$0.contains("CERTIFICATE") && !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
                .joined()
            anchor = Data(base64Encoded: base64, options: .ignoreUnknownCharacters)
                .flatMap { SecCertificateCreateWithData(nil, $0 as CFData) }
        } else {
            anchor = nil
        }
    }

    func urlSession(_ session: URLSession,
                    didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust else {
            completionHandler(.performDefaultHandling, nil)
            return
        }
        if let anchor {
            SecTrustSetAnchorCertificates(trust, [anchor] as CFArray)
            SecTrustSetAnchorCertificatesOnly(trust, true)
            var error: CFError?
            if SecTrustEvaluateWithError(trust, &error) {
                completionHandler(.useCredential, URLCredential(trust: trust))
                return
            }
        }
        completionHandler(.performDefaultHandling, nil)
    }
}

// MARK: - Connecting from the app (what the hub's setup.sh does, without a terminal)

let caFile = configDir.appendingPathComponent("hub-ca.pem")

/// The last certificate the hub sends: a homelab's own CA (as setup.sh saves it).
func fetchCA(host: String, port: Int) -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/openssl")
    process.arguments = ["s_client", "-connect", "\(host):\(port)", "-servername", host, "-showcerts"]
    let output = Pipe()
    process.standardOutput = output
    process.standardError = FileHandle.nullDevice
    process.standardInput = Pipe()
    do { try process.run() } catch { return "" }
    (process.standardInput as? Pipe)?.fileHandleForWriting.closeFile()
    let killer = DispatchWorkItem { if process.isRunning { process.terminate() } }
    DispatchQueue.global().asyncAfter(deadline: .now() + 15, execute: killer)
    let text = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    killer.cancel()
    let pattern = try! NSRegularExpression(pattern: "-----BEGIN CERTIFICATE-----[\\s\\S]*?-----END CERTIFICATE-----")
    let range = NSRange(text.startIndex..., in: text)
    guard let last = pattern.matches(in: text, range: range).last, let r = Range(last.range, in: text) else { return "" }
    return String(text[r]) + "\n"
}

extension AppDelegate {
    /// Checks the address and key against the hub, then saves them in device.json (keeping its
    /// other keys), with the hub's CA when it sends one. The old sync journal is set aside, so every
    /// note is matched up again.
    func connectHub(_ args: [String: Any], completion: @escaping (Bool, Any) -> Void) {
        let raw = ((args["origin"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let key = ((args["key"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = URLComponents(string: raw), parts.scheme?.lowercased() == "https",
              let host = parts.host, !host.isEmpty, parts.path.isEmpty || parts.path == "/",
              parts.query == nil, parts.fragment == nil, parts.user == nil else {
            completion(false, "That isn't an Agentum address (https://…).")
            return
        }
        guard key.range(of: "^[A-Za-z0-9_-]{32,}$", options: .regularExpression) != nil else {
            completion(false, "That code has no key in it: copy it again from Agentum.")
            return
        }
        let origin = "https://\(host)" + (parts.port.map { ":\($0)" } ?? "")
        DispatchQueue.global(qos: .userInitiated).async {
            try? FileManager.default.createDirectory(at: configDir, withIntermediateDirectories: true)
            let pem = fetchCA(host: host, port: parts.port ?? 443)
            let trial = configDir.appendingPathComponent("hub-ca.pem.new")
            if !pem.isEmpty { try? pem.write(to: trial, atomically: true, encoding: .utf8) }
            let probe = HubConfig(origin: URL(string: origin)!, key: key, ca: pem.isEmpty ? nil : trial)
            // HubTrust falls back to the system's trust when the hub's certificate is a public one.
            self.hubFetch(["method": "GET", "path": "/api/floatnote-device/look", "timeout": 10], hub: probe) { ok, out in
                let fail = { (message: String) in
                    try? FileManager.default.removeItem(at: trial)
                    completion(false, message)
                }
                guard ok, let answer = out as? [String: Any], let status = answer["status"] as? Int else {
                    fail("Couldn't reach \(origin): \(out).")
                    return
                }
                if status == 401 || status == 403 {
                    fail("Agentum refused that code. Copy it again from Agentum (Plugins → Agentum Notes).")
                    return
                }
                guard status == 200 else {
                    fail("Agentum answered \(status): is Agentum Notes on in its plugins?")
                    return
                }
                var hub: [String: Any] = ["origin": origin, "key": key]
                let fm = FileManager.default
                if !pem.isEmpty {
                    try? fm.removeItem(at: caFile)
                    try? fm.moveItem(at: trial, to: caFile)
                    try? fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: caFile.path)
                    hub["ca"] = caFile.path
                }
                var config: [String: Any] = [:]
                if fm.fileExists(atPath: deviceFile.path) {
                    if let existing = readJSON(deviceFile) {
                        config = existing
                    } else {
                        try? fm.removeItem(at: deviceFile.appendingPathExtension("bak"))
                        try? fm.copyItem(at: deviceFile, to: deviceFile.appendingPathExtension("bak"))
                    }
                }
                config["hub"] = hub
                do {
                    let data = try JSONSerialization.data(withJSONObject: config, options: [.prettyPrinted, .sortedKeys])
                    try data.write(to: deviceFile, options: .atomic)
                    try fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: deviceFile.path)
                } catch {
                    completion(false, "Couldn't save the connection: \(error.localizedDescription)")
                    return
                }
                for journal in [syncFile, configDir.appendingPathComponent("sync-mote.json")] where fm.fileExists(atPath: journal.path) {
                    let bak = journal.deletingPathExtension().appendingPathExtension("json.bak")
                    try? fm.removeItem(at: bak)
                    try? fm.moveItem(at: journal, to: bak)
                }
                completion(true, ["origin": origin])
            }
        }
    }
}

// MARK: - Self test

func runSelfTest() -> Int32 {
    guard ProcessInfo.processInfo.environment["AGENTUM_NOTES_DIR"] != nil || ProcessInfo.processInfo.environment["FLOATNOTE_DIR"] != nil else {
        print("selftest: set AGENTUM_NOTES_DIR to a disposable directory")
        return 1
    }
    var failures = 0
    func check(_ condition: Bool, _ label: String) {
        if condition { print("ok   \(label)") }
        else { print("FAIL \(label)"); failures += 1 }
    }

    let fm = FileManager.default

    check(titleOf("# Hello\n\nworld") == "Hello", "title of heading")
    check(titleOf("- [ ] a task") == "a task", "title of checklist")
    check(subtitleOf("# Hello\n\nsecond line") == "second line", "subtitle")

    let hub = HubConfig(origin: URL(string: "https://dash.example.org/")!, key: "k", ca: nil)
    let ticket = "0123456789abcdef0123456789ABCDEF"
    func link(_ query: String) -> URL { URL(string: "agentum-notes://open?\(query)")! }
    check(launchTicket(link("origin=https://dash.example.org&ticket=\(ticket)"), hub: hub) == ticket, "link from the hub gives its ticket")
    check(launchTicket(link("origin=https%3A%2F%2Fdash.example.org&ticket=\(ticket)"), hub: hub) == ticket, "an encoded origin too (URLSearchParams encodes it)")
    check(launchTicket(link("origin=https://DASH.example.org:443&ticket=\(ticket)"), hub: hub) == ticket, "origins compare as a browser writes them")
    check(launchTicket(link("origin=https://evil.example&ticket=\(ticket)"), hub: hub) == nil, "link from another site gives no ticket")
    check(launchTicket(link("origin=https://dash.example.org:8443&ticket=\(ticket)"), hub: hub) == nil, "another port is another site")
    check(launchTicket(link("origin=https://dash.example.org&ticket=short"), hub: hub) == nil, "a malformed ticket is refused")
    check(launchTicket(link("origin=https://dash.example.org&ticket=\(ticket)"), hub: nil) == nil, "no hub, no ticket")
    check(launchTicket(URL(string: "agentum-notes://other?origin=https://dash.example.org&ticket=\(ticket)")!, hub: hub) == nil, "only the open link")

    let web = URL(fileURLWithPath: "/Applications/Agentum Notes.app/Contents/Resources/web", isDirectory: true)
    check(allowedPage(web.appendingPathComponent("index.html")), "floating page may load")
    check(allowedPage(web.appendingPathComponent("notes.html")), "notes page may load")
    check(!allowedPage(web.appendingPathComponent("other.html")), "other pages may not load")

    do {
        let id = try createNote()
        check(validID(id), "create returns a valid id")
        check(fm.fileExists(atPath: try notePath(id).path), "created file exists")

        let written = try writeNote(id, "# Hello\n\nworld")
        check((written["mtime"] as? Double ?? 0) > 0, "write returns mtime")
        let read = try readNote(id)
        check(read["md"] as? String == "# Hello\n\nworld", "roundtrip content")

        let listed = listNotes()
        check(listed.contains { $0["id"] as? String == id && $0["title"] as? String == "Hello" }, "list sees title")

        try deleteNote(id)
        check(!fm.fileExists(atPath: try notePath(id).path), "delete removes note")
        check(listDeleted().contains { $0["id"] as? String == id }, "deleted list sees note")

        let restored = try restoreNote(id)
        check(fm.fileExists(atPath: try notePath(restored).path), "restore brings note back")
        check(!listDeleted().contains { $0["id"] as? String == id }, "deleted list is empty")

        let empty = try createNote()
        try deleteNote(empty)
        check(!fm.fileExists(atPath: try notePath(empty).path), "empty note is removed")
        check(!listDeleted().contains { $0["id"] as? String == empty }, "empty note is not in deleted")

        check(try CommandDispatch.run("broadcast", ["name": "changed", "data": ["id": id]],
                                      app: nil, from: .notes) as? Bool == true, "broadcast answers true")
        check((try? CommandDispatch.run("broadcast", [:], app: nil)) == nil, "broadcast needs a name")
        check(try CommandDispatch.run("float", ["id": id], app: nil, from: .notes) as? Bool == true, "float answers true")
        check(try CommandDispatch.run("showNotes", [:], app: nil) as? Bool == true, "showNotes answers true")
        check((try CommandDispatch.run("version", [:], app: nil) as? [String: String])?["installed"] != nil, "version answers the installed release")
    } catch {
        print("FAIL threw: \(error)")
        failures += 1
    }

    print(failures == 0 ? "PASS" : "FAILED (\(failures))")
    return failures == 0 ? 0 : 1
}

// MARK: - main

if CommandLine.arguments.contains("--selftest") {
    exit(runSelfTest())
}

// A restart into an update (see restartIfUpdated): let the old copy quit first, it holds the hotkey.
if let i = CommandLine.arguments.firstIndex(of: "--after"), i + 1 < CommandLine.arguments.count,
   let old = pid_t(CommandLine.arguments[i + 1]) {
    var waited = 0
    while kill(old, 0) == 0 && waited < 100 {
        usleep(100_000)
        waited += 1
    }
}

migrateFromMote()

let application = NSApplication.shared
let appDelegate = AppDelegate()
application.delegate = appDelegate
application.setActivationPolicy(.regular)
application.run()
