// RustyTree NT object manager in JavaScript (Bun/Node/browser).
// Same contract as py-objects/ and the Rust authority: named tree,
// generational handles, refcounting, NTSTATUS-shaped errors.
// JS branch of the tree: shell UI, console, config, scripting.

export const STATUS = {
  SUCCESS: 0x00000000,
  INVALID_HANDLE: 0xc0000008,
  OBJECT_NAME_NOT_FOUND: 0xc0000034,
  OBJECT_NAME_COLLISION: 0xc0000035,
  ABANDONED: 0x00000080,
  TIMEOUT: 0x00000102,
};

export class NtStatusError extends Error {
  constructor(status, what = "") {
    super(`NTSTATUS 0x${status.toString(16).padStart(8, "0")} ${what}`.trim());
    this.status = status;
  }
}

export class ObjectManager {
  #slots = [];
  #generations = [];
  #free = [];
  #names = new Map();

  #insert(obj) {
    let slot;
    if (this.#free.length) {
      slot = this.#free.pop();
      this.#generations[slot] += 1;
    } else {
      slot = this.#slots.length;
      this.#slots.push(null);
      this.#generations.push(1);
    }
    this.#slots[slot] = obj;
    obj.refcount += 1;
    return Object.freeze({ slot, generation: this.#generations[slot] });
  }

  #resolve(handle) {
    const obj = this.#slots[handle.slot];
    if (!obj || this.#generations[handle.slot] !== handle.generation) {
      throw new NtStatusError(STATUS.INVALID_HANDLE, `stale ${handle.slot}:${handle.generation}`);
    }
    return obj;
  }

  create(type, name = null, body = {}) {
    if (name !== null && this.#names.has(name)) {
      throw new NtStatusError(STATUS.OBJECT_NAME_COLLISION, name);
    }
    const obj = { type, name, refcount: 0, body: { ...body }, waiters: [], signaled: false };
    if (name !== null) {
      this.#names.set(name, obj);
      obj.refcount += 1; // directory reference
    }
    return this.#insert(obj);
  }

  open(name) {
    const obj = this.#names.get(name);
    if (!obj) throw new NtStatusError(STATUS.OBJECT_NAME_NOT_FOUND, name);
    return this.#insert(obj);
  }

  duplicate(handle) {
    return this.#insert(this.#resolve(handle));
  }

  close(handle) {
    const obj = this.#resolve(handle);
    this.#slots[handle.slot] = null;
    this.#free.push(handle.slot);
    obj.refcount -= 1;
    if (obj.refcount === 0 && obj.name !== null) this.#names.delete(obj.name);
  }

  makeTemporary(handle) {
    const obj = this.#resolve(handle);
    if (obj.name !== null && this.#names.get(obj.name) === obj) {
      this.#names.delete(obj.name);
      obj.refcount -= 1;
    }
    obj.name = null;
  }

  query(handle) {
    const obj = this.#resolve(handle);
    return { type: obj.type, name: obj.name, refcount: obj.refcount, body: { ...obj.body } };
  }

  listNames(prefix = "\\") {
    return [...this.#names.keys()].filter((n) => n.startsWith(prefix)).sort();
  }

  createEvent(name = null, signaled = false) {
    const h = this.create("Event", name);
    this.#resolve(h).signaled = signaled;
    return h;
  }

  setEvent(handle) {
    const obj = this.#resolve(handle);
    obj.signaled = true;
    for (const wake of obj.waiters.splice(0)) wake(STATUS.SUCCESS);
  }

  resetEvent(handle) {
    this.#resolve(handle).signaled = false;
  }

  wait(handle, timeoutMs = null) {
    const obj = this.#resolve(handle);
    if (obj.signaled) return Promise.resolve(STATUS.SUCCESS);
    return new Promise((resolve) => {
      const wake = (status) => {
        clearTimeout(timer);
        resolve(status);
      };
      const timer =
        timeoutMs === null
          ? null
          : setTimeout(() => {
              obj.waiters = obj.waiters.filter((w) => w !== wake);
              resolve(STATUS.TIMEOUT);
            }, timeoutMs);
      obj.waiters.push(wake);
    });
  }
}
