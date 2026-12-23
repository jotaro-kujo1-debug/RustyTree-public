// Real-run proof: bun proof-objects.js  (or node proof-objects.js)
import { ObjectManager, STATUS, NtStatusError } from "./rustytree-objects.js";

const om = new ObjectManager();
const driver = om.create("Driver", "\\Driver\\RustyEcho");
const device = om.create("Device", "\\Device\\RustyEcho0", { driver: "\\Driver\\RustyEcho" });
console.log("names:", om.listNames());
console.log("device:", om.query(device));

const opened = om.open("\\Device\\RustyEcho0");
const dup = om.duplicate(opened);
console.log("refcount with 3 handles + directory:", om.query(device).refcount);

try {
  om.create("Device", "\\Device\\RustyEcho0");
  console.log("collision: NOT DETECTED (bug)");
} catch (e) {
  console.assert(e instanceof NtStatusError && e.status === STATUS.OBJECT_NAME_COLLISION);
  console.log("collision: STATUS_OBJECT_NAME_COLLISION ok");
}

om.close(dup);
const stale = om.createEvent();
om.close(stale);
const reused = om.create("Event", "\\BaseNamedObjects\\ReusedSlot");
try {
  om.query(stale);
  console.log("stale handle: ALIASED (bug)");
} catch (e) {
  console.assert(e.status === STATUS.INVALID_HANDLE);
  console.log("stale handle: STATUS_INVALID_HANDLE ok, reused slot is", om.query(reused).name);
}

const ev = om.createEvent("\\BaseNamedObjects\\PaintDone");
setTimeout(() => om.setEvent(ev), 50);
console.log("event wait status: 0x" + (await om.wait(ev, 2000)).toString(16).padStart(8, "0"));
console.log("event timeout status: 0x" + (await om.wait(om.createEvent(), 30)).toString(16).padStart(8, "0"));

for (const h of [driver, device, reused, ev]) om.makeTemporary(h);
for (const h of [driver, device, opened, reused, ev]) om.close(h);
console.log("remaining names:", om.listNames());
console.log("PROOF OK");
