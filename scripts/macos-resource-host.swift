import AppKit
import CoreGraphics
import Foundation

@main
struct ResourceHost {
  static func main() throws {
    guard CommandLine.arguments.count == 4 else {
      throw Failure.arguments
    }
    let executable = CommandLine.arguments[1]
    let readyURL = URL(fileURLWithPath: CommandLine.arguments[2])
    let shutdownURL = URL(fileURLWithPath: CommandLine.arguments[3])
    let desktop = Process()
    desktop.executableURL = URL(fileURLWithPath: executable)
    desktop.standardOutput = FileHandle.nullDevice
    desktop.standardError = FileHandle.nullDevice
    let start = ProcessInfo.processInfo.systemUptime
    try desktop.run()
    let pid = desktop.processIdentifier
    defer {
      if desktop.isRunning {
        desktop.terminate()
      }
    }

    var visible = false
    for _ in 0..<225 {
      guard desktop.isRunning else { throw Failure.earlyExit }
      if FileManager.default.fileExists(atPath: shutdownURL.path) {
        throw Failure.shutdownBeforeReady
      }
      let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        as? [[String: Any]] ?? []
      if windows.contains(where: { item in
        guard item[kCGWindowOwnerPID as String] as? Int32 == pid,
              item[kCGWindowLayer as String] as? Int == 0,
              let bounds = item[kCGWindowBounds as String] as? [String: Any],
              let width = bounds["Width"] as? Double,
              let height = bounds["Height"] as? Double else {
          return false
        }
        return width >= 640 && height >= 420
      }) {
        visible = true
        break
      }
      Thread.sleep(forTimeInterval: 0.2)
    }
    guard visible else { throw Failure.noWindow }
    let elapsed = Int((ProcessInfo.processInfo.systemUptime - start) * 1000)
    let ready = try JSONSerialization.data(
      withJSONObject: ["pid": Int(pid), "coldStartMs": elapsed],
      options: [.sortedKeys]
    )
    try ready.write(to: readyURL, options: .atomic)

    while !FileManager.default.fileExists(atPath: shutdownURL.path) {
      guard desktop.isRunning else { throw Failure.earlyExit }
      Thread.sleep(forTimeInterval: 0.1)
    }
    guard let application = NSRunningApplication(processIdentifier: pid) else {
      throw Failure.quitRejected
    }
    guard application.terminate() else { throw Failure.quitRejected }
    for _ in 0..<150 {
      if !desktop.isRunning { break }
      Thread.sleep(forTimeInterval: 0.2)
    }
    guard !desktop.isRunning, desktop.terminationStatus == 0 else {
      throw Failure.quitFailed
    }
  }

  enum Failure: Error {
    case arguments
    case earlyExit
    case noWindow
    case shutdownBeforeReady
    case quitRejected
    case quitFailed
  }
}
