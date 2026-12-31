// Native-adapter composition candidate for host status projections.
// Import only from an independently authenticated local host, never from
// URL parameters, web content, or untrusted frames.
// No socket, HTTP, WebSocket, fetch, storage, timer, or control mutations.
import { OFFLINE, ProjectionSessionFence } from "./model.mjs";

function require(ok) {
  if (!ok) throw new TypeError("unverified local status bridge");
}

/**
 * bridge is a private, typed closure supplied by a trusted local native
 * adapter after authenticating the OS peer/operator/grant and binding
 * owner/host. The JS port enforces presentation, monotonicity, and race
 * invariants; it does not authenticate the transport or issue authority.
 *
 * read(scope) -> host-projected v1 status snapshot (JSON object)
 * retire(scope) -> revoke the authenticated local status session
 *
 * No default implementation exists in production. Any malformed, foreign,
 * stale, replayed, or failed read fails closed to OFFLINE and retires the
 * port permanently; a new session requires a new authenticated instance.
 */
export class StatusLocalHostPort {
  #bridge;
  #scope;
  #fence;
  #onChange;
  #model = OFFLINE;
  #closed = false;
  #busy = false;
  #epoch = 0;

  constructor(bridge, owner, host, onChange = null) {
    require(
      bridge &&
        typeof bridge.read === "function" &&
        typeof bridge.retire === "function" &&
        (onChange === null || typeof onChange === "function"),
    );
    this.#fence = new ProjectionSessionFence(owner, host);
    this.#bridge = bridge;
    this.#scope = Object.freeze({ owner, host });
    this.#onChange = onChange;
  }

  get model() {
    return this.#model;
  }

  get closed() {
    return this.#closed;
  }

  get scope() {
    return this.#scope;
  }

  #current(epoch) {
    return !this.#closed && this.#epoch === epoch;
  }

  #notify(model) {
    if (!this.#onChange) return;
    try {
      this.#onChange(model);
    } catch {
      // Presentation callback faults must not break session retirement.
    }
  }

  close() {
    if (this.#closed) return;
    this.#closed = true;
    this.#epoch++;
    this.#busy = false;
    this.#model = this.#fence.close();
    this.#notify(this.#model);
    try {
      Promise.resolve(this.#bridge.retire(this.#scope)).catch(() => {});
    } catch {
      // Native session expiry and broker revocation remain authoritative.
    }
  }

  async read() {
    if (this.#closed || this.#busy) return false;
    const epoch = this.#epoch;
    this.#busy = true;
    try {
      const raw = await this.#bridge.read(this.#scope);
      if (!this.#current(epoch)) return false;
      const next = this.#fence.project(raw);
      if (next === null || !next.connected) {
        this.close();
        return false;
      }
      this.#model = next;
      this.#notify(next);
      return true;
    } catch {
      this.close();
      return false;
    } finally {
      if (this.#current(epoch)) this.#busy = false;
    }
  }
}
