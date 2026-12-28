import AppKit
import Foundation
import WebKit

final class BundleAssets: NSObject, WKURLSchemeHandler {
    let root: URL
    let csp: String

    init(root: URL, csp: String) {
        self.root = root.resolvingSymlinksInPath()
        self.csp = csp
    }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        do {
            guard let url = task.request.url, url.host == "localhost" else {
                throw URLError(.unsupportedURL)
            }
            let name = url.path == "/" ? "index.html" : String(url.path.dropFirst())
            let path = root.appendingPathComponent(name).standardizedFileURL.resolvingSymlinksInPath()
            guard path.path.hasPrefix(root.path + "/") else { throw URLError(.noPermissionsToReadFile) }
            let types = ["html": "text/html; charset=utf-8", "js": "text/javascript", "mjs": "text/javascript", "css": "text/css"]
            let data = try Data(contentsOf: path)
            guard let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: [
                "Content-Type": types[path.pathExtension] ?? "application/octet-stream",
                "Content-Security-Policy": csp,
                "X-Content-Type-Options": "nosniff",
            ]) else { throw URLError(.badServerResponse) }
            task.didReceive(response)
            task.didReceive(data)
            task.didFinish()
        } catch {
            task.didFailWithError(error)
        }
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

@main
struct PreviewAcceptance {
    static func main() throws {
        let args = CommandLine.arguments
        let root = URL(fileURLWithPath: args[1], isDirectory: true)
        let pdf = try Data(contentsOf: URL(fileURLWithPath: args[2]))
        let config = try Data(contentsOf: URL(fileURLWithPath: args[3]))
        guard let settings = try JSONSerialization.jsonObject(with: config) as? [String: Any],
              let app = settings["app"] as? [String: Any],
              let security = app["security"] as? [String: Any],
              let csp = security["csp"] as? String else { throw URLError(.cannotDecodeContentData) }

        let application = NSApplication.shared
        application.setActivationPolicy(.regular)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        if #available(macOS 14.0, *) {
            configuration.preferences.inactiveSchedulingPolicy = .none
        }
        configuration.setURLSchemeHandler(BundleAssets(root: root, csp: csp), forURLScheme: "tauri")
        let fixture = """
        const pdf = { media: "pdf", base64: "\(pdf.base64EncodedString())" };
        const filename = "two-pages.pdf";
        const bytes = \(pdf.count);
        const project = { id: "/preview-fixture", name: "Preview fixture", path: "/preview-fixture" };
        window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
        window.__TAURI_INTERNALS__ = {
          transformCallback: () => 1,
          unregisterCallback() {},
          async invoke(command) {
            switch (command) {
              case "list_projects": return [project];
              case "list_sessions": case "detect_tools": case "session_history": return [];
              case "list_project_files": return {
                entries: [{ name: filename, path: filename, kind: "file", bytes }], truncated: false
              };
              case "preview_project_file": return { path: filename, content: "", bytes, binary: pdf };
              case "plugin:event|listen": return 1;
              default: return null;
            }
          }
        };
        const NativeWorker = window.Worker;
        let started = 0;
        let stopped = 0;
        let workerReplies = 0;
        let workerErrors = 0;
        let frames = 0;
        const frame = () => { frames += 1; requestAnimationFrame(frame); };
        requestAnimationFrame(frame);
        window.Worker = class extends NativeWorker {
          constructor(...args) {
            super(...args);
            started += 1;
            this.addEventListener("message", () => { workerReplies += 1; });
            this.addEventListener("error", () => { workerErrors += 1; });
          }
          terminate() { stopped += 1; super.terminate(); }
        };
        const buttons = () => Array.from(document.querySelectorAll("button"));
        const textButton = (name) => buttons().find((button) => button.textContent.trim() === name && !button.disabled);
        let state = "project entry";
        let drawing = "none";
        const canvasHas = (number, rgb) => {
          const label = filename + "，第 " + number + " 页";
          const canvas = Array.from(document.querySelectorAll("canvas")).find((item) => item.getAttribute("aria-label") === label);
          if (!canvas || !canvas.offsetWidth) {
            drawing = canvas ? "canvas hidden" : "canvas absent";
            return false;
          }
          const pixels = Array.from(canvas.getContext("2d").getImageData(50, 50, 1, 1).data).join(",");
          drawing = [canvas.width, canvas.height, pixels].join("/");
          return pixels === rgb;
        };
        window.previewProbe = () => state;
        window.previewDiagnostics = () => JSON.stringify({
          started, stopped, workerReplies, workerErrors, frames, drawing,
          visibility: document.visibilityState,
          panel: Boolean(document.querySelector(".preview-pdf")),
          scripts: performance.getEntriesByType("resource").filter((entry) => entry.name.includes("PreviewPdf") || entry.name.includes("pdf.worker")).length,
        });
        const timer = setInterval(() => {
          if (document.body?.textContent.includes("无法预览此 PDF")) {
            state = "PDF preview reported an error";
            clearInterval(timer);
          } else if (state === "project entry" && textButton("项目文件")) {
            textButton("项目文件").click();
            state = "file list";
          } else if (state === "file list" && buttons().find((button) => button.title === filename)) {
            buttons().find((button) => button.title === filename).click();
            state = "first page";
          } else if (state === "first page" && canvasHas(1, "255,0,0,255")) {
            textButton("下一页").click();
            state = "second page";
          } else if (state === "second page" && canvasHas(2, "0,0,255,255")) {
            document.querySelector('button[aria-label="关闭文件预览"]').click();
            state = "worker cleanup";
          } else if (state === "worker cleanup" && !document.querySelector(".preview-pdf") && started > 0 && started === stopped) {
            state = "pass";
            clearInterval(timer);
          }
        }, 100);
        """
        configuration.userContentController.addUserScript(WKUserScript(source: fixture, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let frame = NSRect(x: 0, y: 0, width: 1400, height: 900)
        let view = WKWebView(frame: frame, configuration: configuration)
        let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = view
        window.makeKeyAndOrderFront(nil)
        application.activate(ignoringOtherApps: true)
        view.load(URLRequest(url: URL(string: "tauri://localhost/")!))
        var status = "loading"
        let deadline = Date(timeIntervalSinceNow: 35)
        while Date() < deadline {
            var pending = true
            view.evaluateJavaScript("window.previewProbe && window.previewProbe()") { value, _ in
                if let next = value as? String { status = next }
                pending = false
            }
            while pending && Date() < deadline {
                RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.08))
            }
            if status == "pass" {
                print("WKWebView: rendered both bundled PDF pages and released the worker")
                return
            }
            if status == "PDF preview reported an error" { break }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.15))
        }
        var diagnostics = "unavailable"
        var pending = true
        view.evaluateJavaScript("window.previewDiagnostics && window.previewDiagnostics()") { value, _ in
            if let value = value as? String { diagnostics = value }
            pending = false
        }
        let diagnosticsDeadline = Date(timeIntervalSinceNow: 2)
        while pending && Date() < diagnosticsDeadline {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.08))
        }
        FileHandle.standardError.write(Data("WKWebView preview stopped at \(status). \(diagnostics)\n".utf8))
        exit(1)
    }
}
