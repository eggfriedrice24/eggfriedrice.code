/// <reference types="vite/client" />
// Helpers for the tests: the fixtures of efr-protocol by name, and the event fixtures as
// envelopes and subscribe items. Only test files import this module.

import { decodeEventEnvelope, decodeSubscribeItem } from "./envelope";
import type { EventEnvelope, SubscribeItem } from "./wire";

// The frozen fixtures of efr-protocol: the same JSON that the Rust tests read.
const FIXTURES = import.meta.glob<unknown>(
  "../../../../crates/efr-protocol/fixtures/v1/**/*.json",
  { eager: true, import: "default" },
);

export const CONVERSATION = "019a9b1c-3d00-7a10-8b20-000000000001";
export const TURN = "019a9b1c-3d00-7a10-8b20-000000000002";
export const CALL = "019a9b1c-3d00-7a10-8b20-000000000004";

/** The fixture `name` under fixtures/v1/ of efr-protocol, without `.json`. */
export function protocolFixture(name: string): unknown {
  const path = Object.keys(FIXTURES).find((key) => key.endsWith(`/v1/${name}.json`));
  if (path === undefined) {
    throw new Error(`no fixture ${name}`);
  }
  return FIXTURES[path];
}

/** The raw event item of fixture `events/<name>.json` at sequence number `seq`. */
export function rawEvent(name: string, seq: number, overrides: object = {}): unknown {
  const body = protocolFixture(`events/${name}`);
  return {
    kind: "event",
    seq,
    at: "2026-10-26T12:00:00Z",
    conversation_id: CONVERSATION,
    event: typeof body === "object" && body !== null ? { ...body, ...overrides } : body,
  };
}

/** The event of fixture `events/<name>.json` as an envelope at sequence number `seq`. */
export function fixtureEvent(name: string, seq: number, overrides: object = {}): EventEnvelope {
  const decoded = decodeEventEnvelope(rawEvent(name, seq, overrides));
  if (!decoded.ok) {
    throw new Error(`fixture ${name} does not decode: ${decoded.reason}`);
  }
  return decoded.value;
}

/** Decodes a raw subscribe item, or throws. */
export function item(raw: unknown): SubscribeItem {
  const decoded = decodeSubscribeItem(raw);
  if (!decoded.ok) {
    throw new Error(`the item does not decode: ${decoded.reason}`);
  }
  return decoded.value;
}

/** The raw subscribe item fixture `conversation_subscribe_item_<name>.json`. */
export function rawItem(name: string): unknown {
  return protocolFixture(`conversation_subscribe_item_${name}`);
}
