// Registree control client: the phone/control-window seat in membrane form.
// Connects to the Go broker, asks for state and a launch token, prints both.
// The hosted space window will speak this same frame protocol.
import net from "node:net";

const addr = process.argv[2] ?? "127.0.0.1:47610";
const seat = process.argv[3] ?? "phone";
const app = process.argv[4] ?? "notepad.exe";
const [host, port] = addr.split(":");

const sock = net.createConnection(Number(port), host);
let buf = "";
const waiters = [];

function send(frame) {
  sock.write(JSON.stringify(frame) + "\n");
}
function next() {
  return new Promise((resolve) => waiters.push(resolve));
}
sock.on("data", (chunk) => {
  buf += chunk.toString("utf8");
  let i;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i);
    buf = buf.slice(i + 1);
    if (line.trim()) waiters.shift()?.(JSON.parse(line));
  }
});

await new Promise((resolve) => sock.once("connect", resolve));
send({ type: "hello", id: "c1", role: "phone", seat });
const welcome = await next();
console.log("welcome session=" + welcome.session + " seq=" + welcome.state.seq);

send({ type: "heartbeat", id: "c2" });
await next();

send({ type: "launch_request", id: "c3", app });
const grant = await next();
console.log("launch_token app=" + grant.app + " token=" + grant.token);

send({ type: "state_query", id: "c4" });
const state = await next();
console.log("state " + JSON.stringify(state.state));
sock.end();
