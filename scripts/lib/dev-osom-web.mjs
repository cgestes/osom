// `scripts/dev-osom --web [--port N]`: Osom in a browser against the gateway in
// $OSOM_CONFIG, on one origin as `serve-osom-web.sh` does: `dx serve` for
// osom-web at `/`, the gateway at `/_zeroclaw`, and that config at
// `config.json`. Pages are signed in with the config's device token, so no
// browser needs pairing.
//
// dx's own `[[web.proxy]]` can't do this: it speaks plain HTTP only, keeps the
// `/_zeroclaw` prefix, and drops the `zeroclaw.v1` WebSocket subprotocol.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import path from "node:path";
import tls from "node:tls";

function fail(message) {
  console.error(`dev-osom --web: ${message}`);
  process.exit(1);
}

const portArg = process.argv.indexOf("--port");
const defaultPort = Number(process.env.OSOM_WEB_DEFAULT_PORT || 8080);
const port = portArg > 0 ? Number(process.argv[portArg + 1]) : defaultPort;
if (!Number.isInteger(port) || port < 1 || port > 65535) fail("usage: scripts/dev-osom --web [--port N]");

const configPath = process.env.OSOM_CONFIG;
if (!configPath) fail("OSOM_CONFIG is not set; run this through scripts/dev-osom --web");
const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
const zeroclaw = String(config.zeroclaw || "").replace(/\/+$/, "");
if (!/^https?:\/\//i.test(zeroclaw)) fail(`${configPath}: "zeroclaw" must be an http(s) URL, not "${zeroclaw}"`);
const gateway = new URL(zeroclaw);

// Loading the dev profile also adopts any previously paired v1 gateway. The
// hub also names the localStorage key each origin of this server reads its
// token from, so this script never builds one itself.
const origins = [`http://localhost:${port}`, `http://127.0.0.1:${port}`];
const [tokenFile, ...keyLines] = execFileSync("cargo", [
  "run", "--quiet", "--locked", "-p", "osom-hub", "--example", "dev_gateway", "--", zeroclaw,
  ...origins.flatMap((origin) => ["--web-origin", origin]),
], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim().split("\n");
const tokenKeys = Object.fromEntries(keyLines.map((line) => line.split("\t")));
const token = fs.existsSync(tokenFile) ? fs.readFileSync(tokenFile, "utf8").trim() : "";
const asScript = (value) => JSON.stringify(value).replace(/</g, "\\u003c");
const signIn = token
  ? `<script>try{const k=${asScript(tokenKeys)}[location.origin];if(k)localStorage.setItem(k,${asScript(token)})}catch(e){}</script>`
  : "";
const pageConfig = JSON.stringify({ ...config, zeroclaw: "/_zeroclaw" });

const dxPort = await new Promise((resolve) => {
  const s = net.createServer().listen(0, "127.0.0.1", () => {
    const { port } = s.address();
    s.close(() => resolve(port));
  });
});
const dxUrl = new URL(`http://127.0.0.1:${dxPort}`);

/** Where a request goes, and its path there. */
function target(url) {
  if (url === "/_osom/health") {
    const root = gateway.pathname.replace(/\/+$/, "").replace(/\/_zeroclaw$/, "");
    return { backend: gateway, path: root + url };
  }
  if (url === "/_zeroclaw" || url.startsWith("/_zeroclaw/") || url.startsWith("/_zeroclaw?")) {
    const rest = url.slice("/_zeroclaw".length);
    const base = gateway.pathname.replace(/\/+$/, "");
    return { backend: gateway, path: base + (rest.startsWith("/") ? rest : "/" + rest) };
  }
  return { backend: dxUrl, path: url };
}

const isHttps = (u) => u.protocol === "https:";
const portOf = (u) => Number(u.port || (isHttps(u) ? 443 : 80));

function headersFor(req, backend) {
  const headers = { ...req.headers, host: backend.host };
  // Keep dx's pages uncompressed so the sign-in script can go in.
  if (backend === dxUrl) delete headers["accept-encoding"];
  return headers;
}

const server = http.createServer((req, res) => {
  if (req.url.split("?")[0] === "/config.json") {
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store" });
    res.end(pageConfig);
    return;
  }
  const { backend, path: upstreamPath } = target(req.url);
  const upstream = (isHttps(backend) ? https : http).request(
    { host: backend.hostname, port: portOf(backend), method: req.method, path: upstreamPath, headers: headersFor(req, backend) },
    (reply) => {
      const html = backend === dxUrl && signIn && /text\/html/.test(reply.headers["content-type"] || "");
      if (!html) {
        res.writeHead(reply.statusCode, reply.statusMessage, reply.rawHeaders);
        reply.pipe(res);
        return;
      }
      const chunks = [];
      reply.on("data", (c) => chunks.push(c));
      reply.on("end", () => {
        let body = Buffer.concat(chunks).toString("utf8");
        body = /<head[^>]*>/i.test(body) ? body.replace(/<head[^>]*>/i, (m) => m + signIn) : signIn + body;
        const headers = { ...reply.headers };
        delete headers["content-length"];
        delete headers["content-encoding"];
        res.writeHead(reply.statusCode, reply.statusMessage, headers);
        res.end(body);
      });
    },
  );
  upstream.on("error", (err) => {
    const what = backend === dxUrl ? "dx serve (still building?)" : `ZeroClaw at ${zeroclaw}`;
    if (!res.headersSent) res.writeHead(502, { "content-type": "text/plain" });
    res.end(`dev-osom --web: ${what} is not answering (${err.message})\n`);
  });
  req.pipe(upstream);
});

// WebSockets are piped byte for byte, so the browser gets the gateway's own handshake.
server.on("upgrade", (req, socket, head) => {
  const { backend, path: upstreamPath } = target(req.url);
  const connect = isHttps(backend)
    ? (cb) => tls.connect({ host: backend.hostname, port: portOf(backend), servername: backend.hostname }, cb)
    : (cb) => net.connect(portOf(backend), backend.hostname, cb);
  const upstream = connect(() => {
    const lines = [`${req.method} ${upstreamPath} HTTP/1.1`];
    for (const [name, value] of Object.entries(headersFor(req, backend))) {
      for (const v of Array.isArray(value) ? value : [value]) lines.push(`${name}: ${v}`);
    }
    upstream.write(lines.join("\r\n") + "\r\n\r\n");
    if (head.length) upstream.write(head);
    upstream.pipe(socket);
    socket.pipe(upstream);
  });
  const close = () => {
    socket.destroy();
    upstream.destroy();
  };
  upstream.on("error", close);
  socket.on("error", close);
});

server.on("error", (err) => fail(`cannot listen on port ${port}: ${err.message}`));
server.listen(port, "127.0.0.1", async () => {
  console.log(`dev-osom --web: http://localhost:${port}`);
  console.log(`  gateway    ${zeroclaw} at /_zeroclaw, space ${config.space}, agent ${config.agent}`);
  console.log(`  sign-in    ${token ? "device token from " + path.basename(tokenFile) : "none found; pair in the page"}`);
  try {
    const health = await fetch(`${zeroclaw}/health`, { signal: AbortSignal.timeout(3000) });
    if (!health.ok) throw new Error(`HTTP ${health.status}`);
  } catch (err) {
    console.warn(`  warning    ZeroClaw is not answering (${err.cause?.code || err.message}).`);
    if (gateway.hostname === "127.0.0.1" || gateway.hostname === "localhost") {
      console.warn("             Start the dev stack with scripts/dev-osom-server-zeroclaw.sh.");
    }
  }
  console.log("  building osom-web with dx; the page is ready when dx says it is serving.\n");
});

// scripts/dev-osom passes the dx at Cargo.lock's Dioxus revision (scripts/lib/dx.sh).
const dx = spawn(
  process.env.OSOM_DX || "dx",
  ["serve", "--web", "--package", "osom-web", "--port", String(dxPort), "--interactive", "false", "--open", "false"],
  { stdio: "inherit" },
);
dx.on("error", (err) => fail(err.code === "ENOENT" ? "the Dioxus CLI (dx) is not installed or not on PATH" : `dx: ${err.message}`));
dx.on("exit", (code, signal) => process.exit(code ?? (signal ? 0 : 1)));
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => dx.kill(sig));
