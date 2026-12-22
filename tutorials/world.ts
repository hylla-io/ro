/**
 * ro's world for the tutorials: the frame's own Vite dev server, started in this process on a free loopback port,
 * with one extra plugin that serves the tutorial stage (tutorials/stage). The stage shows ro's real screens: the Mac's
 * Settings, mounted with a fake of the native side, and the phone app on the in-memory stand-in it already has
 * (frame/src/app/mobile/mock.ts). Screens that are not ro's are drawn picture pages (tutorials/stage/pictures).
 * Made-up names only: my-mac, my-iphone, example.ts.net, 100.64.0.1. Nothing reaches a network; no real data is read.
 */
import { readFile } from "node:fs/promises";
import { createServer as createNetServer } from "node:net";
import { dirname, extname, join, relative, resolve, sep } from "node:path";
import { pathToFileURL } from "node:url";
import type { World } from "./kit/world-type.ts";

export const TUTORIALS_DIR = import.meta.dirname;
export const ROOT = join(TUTORIALS_DIR, "..");
export const FRAME = join(ROOT, "frame");
export const STAGE = join(TUTORIALS_DIR, "stage");

/** The frame's bindings module, which the Mac stage swaps for its fake. */
const BINDINGS = join(FRAME, "src", "shared", "ipc", "bindings");
const FAKE_BINDINGS = join(STAGE, "mac-bindings.ts");

const TYPES: Readonly<Record<string, string>> = { ".html": "text/html; charset=utf-8", ".css": "text/css; charset=utf-8", ".svg": "image/svg+xml" };

/** A loopback port nothing listens on now. */
export async function freePort(): Promise<number> {
  return new Promise((done, fail) => {
    const probe = createNetServer();
    probe.once("error", fail);
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address();
      const port = typeof address === "object" && address !== null ? address.port : 0;
      probe.close(() => done(port));
    });
  });
}

/** True when a path lies inside a folder (or is it). */
export function inside(folder: string, path: string): boolean {
  const rel = relative(folder, path);
  return rel === "" || (!rel.startsWith("..") && !rel.startsWith(sep) && !/^[a-zA-Z]:/.test(rel));
}

/** Where a request for the stage reads its file: a plain name under the stage folder, or null. */
export function stageFile(url: string): string | null {
  const path = decodeURIComponent(url.split(/[?#]/)[0] ?? "");
  if (!path.startsWith("/tutorial/")) return null;
  const rest = path.slice("/tutorial/".length);
  if (!/^[a-z0-9-]+(\/[a-z0-9-]+)*\.(html|css|svg)$/.test(rest)) return null;
  const file = resolve(STAGE, rest);
  return inside(STAGE, file) ? file : null;
}

interface MiniServer {
  middlewares: { use(fn: (req: { url?: string }, res: { statusCode: number; setHeader(k: string, v: string): void; end(body: string): void }, next: () => void) => void): void };
  transformIndexHtml(url: string, html: string): Promise<string>;
}

/** The plugin: serves the stage pages and swaps the Mac's native bindings for the stage's fake. */
function stagePlugin() {
  return {
    name: "ro-tutorial-stage",
    enforce: "pre" as const,
    configureServer(server: MiniServer) {
      server.middlewares.use((req, res, next) => {
        const file = stageFile(req.url ?? "");
        if (file === null) return next();
        void (async () => {
          try {
            let text = await readFile(file, "utf8");
            if (extname(file) === ".html") {
              text = text.replaceAll("%STAGE%", "/@fs" + STAGE);
              if (!file.includes(sep + "pictures" + sep)) text = await server.transformIndexHtml(req.url ?? "/", text);
            }
            res.statusCode = 200;
            res.setHeader("content-type", TYPES[extname(file)] ?? "text/plain");
            res.setHeader("cache-control", "no-store");
            res.end(text);
          } catch {
            res.statusCode = 404;
            res.end("not found");
          }
        })();
      });
    },
    async resolveId(this: { resolve(source: string, importer?: string, options?: { skipSelf?: boolean }): Promise<{ id: string } | null> }, source: string, importer?: string) {
      // The stage's own files import packages as the frame does: from the frame's node_modules.
      if (importer !== undefined && inside(STAGE, importer.split("?")[0]!) && !source.startsWith(".") && !source.startsWith("/") && !source.startsWith("$") && !source.startsWith("\0")) {
        return this.resolve(source, join(FRAME, "index.html"), { skipSelf: true });
      }
      // Every import of the bindings but the fake's own goes to the fake.
      if (importer === undefined || importer.split("?")[0] === FAKE_BINDINGS) return null;
      const target = source.startsWith(".") ? resolve(dirname(importer), source) : source;
      if (target.replace(/\.ts$/, "") === BINDINGS) return FAKE_BINDINGS;
      return null;
    },
  };
}

/** Starts the world: the frame's dev server with the stage. Stop it when the run is over. */
export async function startWorld(): Promise<World> {
  const vite = (await import(pathToFileURL(join(FRAME, "node_modules", "vite", "dist", "node", "index.js")).href)) as {
    createServer(config: Record<string, unknown>): Promise<{ listen(): Promise<unknown>; close(): Promise<void> }>;
  };
  const port = await freePort();
  const server = await vite.createServer({
    configFile: join(FRAME, "vite.config.ts"),
    root: FRAME,
    logLevel: "error",
    clearScreen: false,
    plugins: [stagePlugin()],
    server: { host: "127.0.0.1", port, strictPort: true, hmr: false, watch: null, fs: { allow: [FRAME, STAGE] } },
  });
  await server.listen();
  return {
    base: "http://127.0.0.1:" + port,
    async stop() {
      await server.close();
    },
  };
}
