import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { extname, resolve, sep } from "node:path";

function makePdf() {
  const page = (contents) =>
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents " +
    contents +
    " 0 R >>";
  const stream = (rgb) => {
    const data = rgb + " rg 0 0 100 100 re f\n";
    return "<< /Length " + data.length + " >>\nstream\n" + data + "endstream";
  };
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    page(5),
    page(6),
    stream("1 0 0"),
    stream("0 0 1"),
  ];
  let pdf = "%PDF-1.7\n";
  const offsets = objects.map((object, index) => {
    const offset = pdf.length;
    pdf += index + 1 + " 0 obj\n" + object + "\nendobj\n";
    return String(offset).padStart(10, "0") + " 00000 n \n";
  });
  const xref = pdf.length;
  pdf +=
    "xref\n0 7\n0000000000 65535 f \n" +
    offsets.join("") +
    "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n" +
    xref +
    "\n%%EOF\n";
  return Buffer.from(pdf, "ascii");
}

const [input, output] = process.argv.slice(2);
if (input === "--fixture") {
  await writeFile(output, makePdf(), { flag: "wx" });
  process.exit(0);
}

const assets = resolve(input);
const require = createRequire(resolve(output, "package.json"));
const { chromium } = require("playwright");
const tauri = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));

const types = {
  ".css": "text/css",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
};
const server = createServer(async (request, response) => {
  try {
    const url = new URL(request.url, "http://localhost");
    const path = resolve(
      assets,
      url.pathname === "/" ? "index.html" : "." + url.pathname,
    );
    if (!path.startsWith(assets + sep)) throw new Error("Outside build root");
    const body = await readFile(path);
    response
      .writeHead(200, {
        "Content-Type": types[extname(path)] || "application/octet-stream",
        "Content-Security-Policy": tauri.app.security.csp,
        "X-Content-Type-Options": "nosniff",
      })
      .end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));

const pdf = makePdf();
const filename = "two-pages.pdf";
let browser;
try {
  browser = await chromium.launch();
  const page = await browser.newPage({
    viewport: { width: 1400, height: 900 },
  });
  page.setDefaultTimeout(12_000);
  await page.addInitScript(
    ({ binary, bytes, filename }) => {
      const project = {
        id: "preview-project",
        name: "Preview fixture",
        path: "/preview-fixture",
      };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        unregisterCallback() {},
        invoke: async (command) => {
          switch (command) {
            case "list_projects":
              return [project];
            case "list_sessions":
            case "detect_tools":
            case "session_history":
              return [];
            case "list_project_files":
              return {
                entries: [
                  { name: filename, path: filename, kind: "file", bytes },
                ],
                truncated: false,
              };
            case "preview_project_file":
              return { path: filename, content: "", bytes, binary };
            case "plugin:event|listen":
              return 1;
            default:
              return null;
          }
        },
      };
      const NativeWorker = window.Worker;
      window.pdfWorkers = { created: 0, terminated: 0 };
      window.Worker = class extends NativeWorker {
        constructor(...args) {
          super(...args);
          window.pdfWorkers.created++;
        }
        terminate() {
          window.pdfWorkers.terminated++;
          super.terminate();
        }
      };
    },
    {
      binary: { media: "pdf", base64: pdf.toString("base64") },
      bytes: pdf.length,
      filename,
    },
  );

  await page.goto("http://127.0.0.1:" + server.address().port);
  await page.getByRole("button", { name: "项目文件", exact: true }).click();
  await page.getByRole("button", { name: filename }).click();

  async function checkPage(number, rgb) {
    const canvas = page.getByRole("img", {
      name: filename + "，第 " + number + " 页",
    });
    await canvas.waitFor({ state: "visible" });
    const pixel = await canvas.evaluate((element) =>
      Array.from(element.getContext("2d").getImageData(50, 50, 1, 1).data),
    );
    assert.deepEqual(pixel, [...rgb, 255]);
  }

  await checkPage(1, [255, 0, 0]);
  // Mirror the OS-hidden WebKit case without changing the page's PDF data.
  // The render must finish even if the browser never schedules another frame.
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      value: "hidden",
      configurable: true,
    });
    window.requestAnimationFrame = () => 0;
  });
  await page.getByRole("button", { name: "下一页" }).dispatchEvent("click");
  await checkPage(2, [0, 0, 255]);
  await page.getByRole("button", { name: "上一页" }).dispatchEvent("click");
  await checkPage(1, [255, 0, 0]);
  await page
    .getByRole("button", { name: "关闭文件预览" })
    .dispatchEvent("click");
  await page
    .getByRole("img", { name: /two-pages.pdf/ })
    .waitFor({ state: "detached" });
  await page.waitForFunction(
    () =>
      window.pdfWorkers.created > 0 &&
      window.pdfWorkers.created === window.pdfWorkers.terminated,
  );
  console.log(
    "PDF: packaged worker rendered both pages and terminated on close",
  );
} finally {
  await browser?.close();
  await new Promise((closed) => server.close(closed));
}
