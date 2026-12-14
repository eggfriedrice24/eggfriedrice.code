// The app of 0.0.12, which users still run, against the fixtures of this efrd.
//
// generated.ts and generated-zod.ts in this folder are the files of tag v0.0.12, as they
// are: never generate them again. The test pins their SHA-256, so a change of either one
// fails it. The decoder of 0.0.12 (envelope.ts of v0.0.12) skips an event of a kind that
// it does not know, and it also skips a known event whose members fail its schema. So a
// changed event that failed here would not break the app, but the app would lose it:
// a prompt with attachments would not show. This test decodes each event that 0.0.13
// and 0.0.17 changed, and each changed result of a method that the app of 0.0.12
// calls, with the schemas of 0.0.12, and each must pass.
import { describe, expect, it } from "vitest";

import { isJsonObject } from "../../envelope";
import { protocolFixture } from "../../testing";
import { frozenSha256, problem } from "../testing";
import { EVENT_KINDS } from "./generated";
import {
  METHOD_RESULT_SCHEMAS,
  capabilitiesSchema,
  contextPartKindSchema,
  eventSchema,
} from "./generated-zod";

const OLD_EVENT_KINDS: ReadonlySet<string> = new Set<string>(EVENT_KINDS);

/** The events that 0.0.13 gave new members. */
const CHANGED_EVENTS = [
  "events/prompt_queued",
  "events/tool_call_completed",
  "events/turn_started",
] as const;

/**
 * The events that 0.0.17 gave new members: the mode of the conversation, a prompt for
 * the config's mode, and at the end of a turn the files of another program and the
 * names of the git refs that the turn moved (`ref_names` of `undo.roots`). Then the
 * kind of a refusal and an interrupted call, the entries that only a forced undo
 * reverts, the reason of an attachment that goes as a path, the command of a job and
 * the facts of its notice, the limit that held a notice, and what a new protected path
 * does.
 */
const CHANGED_IN_0_0_17 = [
  ["events/turn_started", "mode_pick"],
  ["events/prompt_queued", "default_mode"],
  ["events/turn_completed", "other_files"],
  ["events/turn_failed", "other_files"],
  ["events/turn_interrupted", "other_files"],
  ["events/turn_completed", "ref_names"],
  ["events/turn_failed", "ref_names"],
  ["events/turn_interrupted", "ref_names"],
  ["events/tool_call_completed", "refusal_kind"],
  ["events/tool_call_completed", "interrupted"],
  ["events/turn_interrupted", "stopped_call"],
  ["events/turn_completed", "forced"],
  ["events/turn_failed", "forced"],
  ["events/turn_interrupted", "forced"],
  ["events/prompt_queued", "reason_limit"],
  ["events/job_ended", "command"],
  ["events/job_ended", "does"],
  ["events/job_notice", "facts"],
  ["events/job_notice_held", "limit"],
  ["events/job_notice_held", "limit_of"],
  ["events/sandbox_surface_changed", "does"],
  ["events/surface_question_requested", "does"],
] as const;

/** The SHA-256 of each frozen file, as `git show v0.0.12:app/src/lib/protocol/<file>`. */
const FROZEN_SHA256: Readonly<Record<string, string>> = {
  "generated.ts": "a09862a18d566b6701302aec037f6898268e67b0c9d6edfa51205c399c8a1733",
  "generated-zod.ts": "a2e61eacd9795532b3f022057278543506a7166f921ecbf7b73a0ca1c6f9c6e8",
};

describe("the app of 0.0.12", () => {
  it("keeps the files of tag v0.0.12 as they are", () => {
    expect(frozenSha256(import.meta.dirname, Object.keys(FROZEN_SHA256))).toEqual(FROZEN_SHA256);
  });

  it("reads the hello results with the capabilities of attachments and push", () => {
    const cases = ["hello_result", "hello_result_remote_attach"].map(
      (name) => [name, problem(METHOD_RESULT_SCHEMAS.hello, protocolFixture(name))] as const,
    );
    expect(cases.filter(([, found]) => found !== undefined)).toEqual([]);
    const remote = protocolFixture("hello_result_remote_attach");
    const capabilities = isJsonObject(remote) ? remote["capabilities"] : undefined;
    expect(problem(capabilitiesSchema, capabilities)).toBeUndefined();
  });

  it.each(CHANGED_EVENTS)("reads %s as the event that it knows with no new member", (name) => {
    const value = protocolFixture(name);
    expect(OLD_EVENT_KINDS.has(isJsonObject(value) ? String(value["kind"]) : "")).toBe(true);
    expect(problem(eventSchema, value)).toBeUndefined();
    const event: unknown = eventSchema.parse(value);
    expect(isJsonObject(event) && "attachments" in event).toBe(false);
    expect(isJsonObject(event) && "unread_attachments" in event).toBe(false);
  });

  it.each(CHANGED_IN_0_0_17)(
    "reads %s of 0.0.17 as the event that it knows and drops %s",
    (name, member) => {
      const value = protocolFixture(name);
      expect(OLD_EVENT_KINDS.has(isJsonObject(value) ? String(value["kind"]) : "")).toBe(true);
      expect(problem(eventSchema, value)).toBeUndefined();
      expect(JSON.stringify(value)).toContain(`"${member}"`);
      expect(JSON.stringify(eventSchema.parse(value))).not.toContain(`"${member}"`);
    },
  );

  it("reads the prompt.send result of 0.0.17 and drops mode_pick", () => {
    const schema = METHOD_RESULT_SCHEMAS["prompt.send"];
    const value = protocolFixture("prompt_send_result");
    expect(problem(schema, value)).toBeUndefined();
    expect(JSON.stringify(schema.parse(value))).not.toContain('"mode_pick"');
  });

  it("skips the withheld attachments as an event of a kind that it does not know", () => {
    const value = protocolFixture("events/attachments_withheld");
    expect(OLD_EVENT_KINDS.has(isJsonObject(value) ? String(value["kind"]) : "")).toBe(false);
  });

  it("reads the attachments of the context as a part of a kind that it does not know", () => {
    expect(contextPartKindSchema.parse("attachments")).toBe("unknown");
  });
});
