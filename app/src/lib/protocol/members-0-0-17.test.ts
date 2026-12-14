// The app of 0.0.17 reads each wire member that 0.0.17 adds (plan r017 slice 2, section
// 5): the decoders keep the member as efrd sends it, a word that this build does not know
// reads as `unknown`, and the stream store keeps the facts that the screens read. The
// frozen apps of 0.0.11 and 0.0.12 strip the same members (frozen/*/old-app.test.ts).

import { describe, expect, it } from "vitest";

import { findQuarantine } from "@/lib/stream/reducer";
import { eventItem, run, toolCallStarted, turnStarted } from "@/lib/stream/testing";
import {
  attachmentReasonSchema,
  jobFactsSchema,
  METHOD_RESULT_SCHEMAS,
  pathDoesSchema,
  refusalKindSchema,
  wakeLimitOfSchema,
} from "./generated-zod";
import { CALL, fixtureEvent, item, protocolFixture, rawEvent, TURN } from "./testing";

/** The event of fixture `events/<name>.json` as the app decodes it. */
function decoded(name: string): unknown {
  return fixtureEvent(name, 1).event;
}

const AUTOSTART = {
  path: "/home/me/.config/autostart",
  rule: "floor_created",
  quarantined: true,
  does: "autostart",
  dir: true,
};

describe("the wire members of 0.0.17", () => {
  it("keeps the reason of an attachment that goes as a path, and its limit", () => {
    expect(decoded("prompt_queued")).toMatchObject({
      attachments: [{ name: "shot.png" }, { reason: "pdf_too_large", reason_limit: 5242880 }],
    });
    const put = METHOD_RESULT_SCHEMAS["attachment.put"].parse(
      protocolFixture("attachment_put_result_as_path"),
    );
    expect(put).toMatchObject({ upload: { reason: "pdf_too_large", reason_limit: 5242880 } });
  });

  it("keeps the kind of a refusal and the mark of an interrupted call", () => {
    expect(decoded("tool_call_completed")).toMatchObject({
      refusal: "efr's config (floor)",
      refusal_kind: {
        kind: "delete",
        tree: "/",
        why: "the root directory",
        if_empty: [["$A", "$B"], ["$C"]],
      },
      interrupted: true,
    });
  });

  it("keeps the stopped call of an interrupted turn and the files that only --force reverts", () => {
    const forced = { count: 1, first: "notes.md", plain: 3 };
    expect(decoded("turn_interrupted")).toMatchObject({
      stopped_call: { call_id: CALL, changes: { more: 2, added: 24, removed: 47 } },
      undo: { forced },
    });
    expect(decoded("turn_completed")).toMatchObject({ undo: { forced } });
  });

  it("keeps the limit of a held job notice, the command of a job and the facts of a notice", () => {
    expect(decoded("job_notice_held")).toMatchObject({
      reason: "wake_limit",
      limit: 12,
      limit_of: "daemon",
    });
    expect(decoded("job_ended")).toMatchObject({
      command: "npm run dev",
      surface_changes: [{ rule: "commondir_in_main_git_dir" }, AUTOSTART],
    });
    expect(decoded("job_notice")).toMatchObject({
      facts: { kind: "ended", job_id: "j3", command: "npm run dev", still_runs: true },
    });
  });

  it("keeps what a new protected path does and whether it is a folder, up to the question", () => {
    expect(decoded("sandbox_surface_changed")).toMatchObject({
      changes: expect.arrayContaining([AUTOSTART]),
    });
    const state = run([
      eventItem(1, turnStarted(TURN)),
      eventItem(2, toolCallStarted(TURN, CALL, "shell")),
      item(rawEvent("surface_question_requested", 3)),
    ]);
    expect(findQuarantine(state, CALL)?.changes).toContainEqual(AUTOSTART);
  });

  it("keeps the call that the hidden shell runs", () => {
    const status = METHOD_RESULT_SCHEMAS["shell.status"].parse(
      protocolFixture("shell_status_result_call"),
    );
    expect(status).toMatchObject({ call: { call_id: expect.any(String) } });
  });

  it("reads a word of a later efrd as unknown", () => {
    expect(attachmentReasonSchema.parse("too_blurry")).toBe("unknown");
    expect(pathDoesSchema.parse("login_hook")).toBe("unknown");
    expect(wakeLimitOfSchema.parse("machine")).toBe("unknown");
    expect(refusalKindSchema.parse({ kind: "sudo" })).toEqual({ kind: "unknown" });
    expect(jobFactsSchema.parse({ kind: "restarted", job_id: "j1" })).toEqual({
      kind: "unknown",
    });
  });
});
