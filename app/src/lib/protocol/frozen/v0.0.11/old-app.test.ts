// The app of 0.0.11, which users still run, against the fixtures of this efrd.
//
// generated.ts and generated-zod.ts in this folder are the files of tag v0.0.11, as they
// are: never generate them again. The test pins their SHA-256, so a change of either one
// fails it. A released app reads a list with closed sets of values, and one bad row
// fails its whole watch or subscribe snapshot (spec r012, section 2.1). So each change
// of the protocol must stay additive for these schemas: this test decodes each fixture
// that such an app can receive, with the rules of its decoder (envelope.ts of v0.0.11),
// and it must pass with no error.
import { describe, expect, it } from "vitest";

import { isJsonObject } from "../../envelope";
import { protocolFixture } from "../../testing";
import { frozenSha256, problem } from "../testing";
import { EVENT_KINDS } from "./generated";
import {
  METHOD_RESULT_SCHEMAS,
  conversationSummarySchema,
  eventSchema,
  recentConversationSchema,
} from "./generated-zod";

const OLD_EVENT_KINDS: ReadonlySet<string> = new Set<string>(EVENT_KINDS);

/**
 * An event as the old decoder reads it: a kind that it does not know is an `other`
 * event, which it skips; a kind that it knows must pass its schema.
 */
function eventProblem(value: unknown): string | undefined {
  const kind = isJsonObject(value) ? value["kind"] : undefined;
  if (typeof kind !== "string") {
    return "an event with no kind";
  }
  return OLD_EVENT_KINDS.has(kind) ? problem(eventSchema, value) : undefined;
}

/** A subscribe item as the old decoder reads it: a snapshot checks each event alone. */
function subscribeItemProblem(value: unknown): string | undefined {
  if (!isJsonObject(value)) {
    return "an item that is not an object";
  }
  if (value["kind"] === "event") {
    return eventProblem(value["event"]);
  }
  if (value["kind"] !== "snapshot") {
    return problem(METHOD_RESULT_SCHEMAS["conversation.subscribe"], value);
  }
  const events = Array.isArray(value["events"]) ? value["events"] : [];
  const bad = events
    .map((envelope: unknown) =>
      eventProblem(isJsonObject(envelope) ? envelope["event"] : undefined),
    )
    .find((found) => found !== undefined);
  return bad ?? problem(conversationSummarySchema, value["conversation"]);
}

/** A watch item as the old decoder reads it: each row alone. */
function watchItemProblem(value: unknown): string | undefined {
  if (!isJsonObject(value)) {
    return "an item that is not an object";
  }
  const rows = value["kind"] === "snapshot" ? value["conversations"] : [value["conversation"]];
  return (Array.isArray(rows) ? rows : [])
    .map((row: unknown) => problem(recentConversationSchema, row))
    .find((found) => found !== undefined);
}

/** The SHA-256 of each frozen file, as `git show v0.0.11:app/src/lib/protocol/<file>`. */
const FROZEN_SHA256: Readonly<Record<string, string>> = {
  "generated.ts": "8ba297c031cb57db29d404f3775deb06b25bc977794f2d4e7e39b08f5337d1ca",
  "generated-zod.ts": "7243fe6b446b81ee18abf895c5efe39a0f4ee88fc59829d9977b4b9783990eee",
};

describe("the app of 0.0.11", () => {
  it("keeps the files of tag v0.0.11 as they are", () => {
    expect(frozenSha256(import.meta.dirname, Object.keys(FROZEN_SHA256))).toEqual(FROZEN_SHA256);
  });

  it("reads each summary, list, snapshot and watch item of this efrd with no error", () => {
    const cases: readonly (readonly [string, string | undefined])[] = [
      ["hello_result", problem(METHOD_RESULT_SCHEMAS.hello, protocolFixture("hello_result"))],
      [
        "conversations_list_result",
        problem(
          METHOD_RESULT_SCHEMAS["conversations.list"],
          protocolFixture("conversations_list_result"),
        ),
      ],
      [
        "conversations_recent_result",
        problem(
          METHOD_RESULT_SCHEMAS["conversations.recent"],
          protocolFixture("conversations_recent_result"),
        ),
      ],
      [
        "conversations_search_result",
        problem(
          METHOD_RESULT_SCHEMAS["conversations.search"],
          protocolFixture("conversations_search_result"),
        ),
      ],
      [
        "conversation_subscribe_item_snapshot",
        subscribeItemProblem(protocolFixture("conversation_subscribe_item_snapshot")),
      ],
      [
        "conversation_subscribe_item_snapshot_live",
        subscribeItemProblem(protocolFixture("conversation_subscribe_item_snapshot_live")),
      ],
      [
        "conversation_subscribe_item_event",
        subscribeItemProblem(protocolFixture("conversation_subscribe_item_event")),
      ],
      [
        "conversations_watch_item_snapshot",
        watchItemProblem(protocolFixture("conversations_watch_item_snapshot")),
      ],
      [
        "conversations_watch_item_changed",
        watchItemProblem(protocolFixture("conversations_watch_item_changed")),
      ],
    ];
    expect(cases.filter(([, found]) => found !== undefined)).toEqual([]);
  });

  it("reads a summary of each attention and drops the member", () => {
    const summaries = protocolFixture("conversation_attention");
    expect(Array.isArray(summaries) && summaries.length).toBe(5);
    for (const summary of Array.isArray(summaries) ? summaries : []) {
      const result = conversationSummarySchema.safeParse(summary);
      expect(result.success).toBe(true);
      expect(result.success && "attention" in result.data).toBe(false);
    }
  });

  it("reads the job events with a batch as the events that it knows", () => {
    for (const name of ["events/job_watch_matched", "events/job_ended"]) {
      const value = protocolFixture(name);
      expect(OLD_EVENT_KINDS.has(isJsonObject(value) ? String(value["kind"]) : "")).toBe(true);
      expect(eventProblem(value)).toBeUndefined();
    }
  });

  it.each([
    "events/tool_call_completed",
    "events/turn_completed",
    "events/turn_failed",
    "events/turn_interrupted",
    "events/prompt_queued",
    "events/job_ended",
    "events/job_notice",
    "events/job_notice_held",
    "events/sandbox_surface_changed",
    "events/surface_question_requested",
  ])("reads %s of 0.0.17 as the event that it knows with no error", (name) => {
    const value = protocolFixture(name);
    expect(OLD_EVENT_KINDS.has(isJsonObject(value) ? String(value["kind"]) : "")).toBe(true);
    expect(eventProblem(value)).toBeUndefined();
  });

  it("reads a notice that an hourly limit held with its closed set of reasons", () => {
    const value = protocolFixture("events/job_notice_held");
    expect(isJsonObject(value) && value["limit_of"]).toBe("daemon");
    expect(isJsonObject(value) && value["reason"]).toBe("wake_limit");
    expect(problem(eventSchema, value)).toBeUndefined();
    const event: unknown = eventSchema.parse(value);
    expect(isJsonObject(event) && ("limit" in event || "limit_of" in event)).toBe(false);
  });

  it("skips the events of the model's question as events of a kind that it does not know", () => {
    for (const name of ["events/user_question_requested", "events/user_question_answered"]) {
      const value = protocolFixture(name);
      const kind = isJsonObject(value) ? String(value["kind"]) : "";
      expect(OLD_EVENT_KINDS.has(kind)).toBe(false);
      expect(eventProblem(value)).toBeUndefined();
    }
  });
});
