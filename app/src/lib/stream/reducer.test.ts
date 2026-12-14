/// <reference types="vite/client" />
import * as fc from "fast-check";
import { describe, expect, it } from "vitest";

import type { Attachment, TurnUndoInfo } from "@/lib/protocol/generated";
import { CALL, fixtureEvent, item, rawEvent, rawItem, TURN } from "@/lib/protocol/testing";
import type { DraftPart, Event, EventEnvelope, EventOf, SubscribeItem } from "@/lib/protocol/wire";
import {
  EMPTY_STREAM,
  findApproval,
  inputSummary,
  isQueued,
  pendingApprovals,
  pendingWaits,
  reduce,
  runningTurn,
  type StreamState,
  underlay,
  withLink,
} from "./reducer";
import {
  approvalRequested,
  approvalResolved,
  AT_MS,
  at,
  chunked,
  draftItem,
  envelope,
  eventItem,
  messageCompleted,
  messageUpdated,
  promptQueued,
  run,
  snapshotItem,
  textPart,
  toolCallCompleted,
  toolCallStarted,
  turnCompleted,
  turnStarted,
  userQuestionAnswered,
  userQuestionRequested,
} from "./testing";

const CONVERSATION = "019a9b1c-3d00-7a10-8b20-000000000001";

const events = import.meta.glob<unknown>(
  "../../../../crates/efr-protocol/fixtures/v1/events/*.json",
  { eager: true, import: "default" },
);

function draft(afterSeq: number, part: DraftPart, turnId = TURN): SubscribeItem {
  return draftItem(turnId, afterSeq, part);
}

function event(seq: number, body: Event, time?: string): SubscribeItem {
  return eventItem(seq, body, time);
}

function messageText(state: StreamState, index = 0, turnId = TURN): string | undefined {
  return state.turns.get(turnId)?.messages.get(index)?.buffer.text;
}

describe("messages", () => {
  it("merges drafts and updates of one message", () => {
    const state = run([
      event(1, turnStarted(TURN)),
      draft(1, textPart(0, 0, "The disk ")),
      event(2, messageUpdated(TURN, 0, 0, "The disk is ")),
      draft(2, textPart(0, 9, "is full.")),
    ]);
    expect(messageText(state)).toBe("The disk is full.");
    expect(state.lastSeq).toBe(2);
    expect(state.order).toEqual([TURN]);
    expect(state.loaded).toBe(true);
  });

  it("replaces the text with the completed text and counts a replace", () => {
    const appended = run([
      draft(0, textPart(0, 0, "Hello")),
      event(3, messageCompleted(TURN, 0, "Hello!")),
    ]);
    const message = appended.turns.get(TURN)?.messages.get(0);
    expect(message?.buffer.text).toBe("Hello!");
    expect(message?.final).toBe(true);
    expect(message?.generation).toBe(0);

    const replaced = run([
      draft(0, textPart(0, 0, "Hi")),
      event(3, messageCompleted(TURN, 0, "Hello")),
    ]);
    expect(replaced.turns.get(TURN)?.messages.get(0)?.generation).toBe(1);
  });

  it("drops drafts of a final message and of an ended turn", () => {
    const completed = run([
      event(3, messageCompleted(TURN, 0, "Done.")),
      draft(2, textPart(0, 5, " More")),
    ]);
    expect(messageText(completed)).toBe("Done.");

    const ended = run([
      draft(0, textPart(0, 0, "Half")),
      event(4, { kind: "turn_interrupted", turn_id: TURN }),
      draft(3, textPart(0, 4, " more")),
      draft(3, { kind: "reasoning", offset: 0, delta: "late" }),
    ]);
    const turn = ended.turns.get(TURN);
    expect(turn?.end?.outcome).toBe("interrupted");
    expect(turn?.messages.get(0)?.final).toBe(true);
    expect(messageText(ended)).toBe("Half");
    expect(turn?.reasoning.text).toBe("");
  });

  it("skips duplicate events of a replay", () => {
    const update = messageUpdated(TURN, 0, 0, "once");
    const state = run([event(5, update), event(5, update), event(4, update)]);
    expect(messageText(state)).toBe("once");
  });

  it("keeps the messages of one turn apart by index", () => {
    const state = run([draft(0, textPart(0, 0, "first")), draft(0, textPart(1, 0, "second"))]);
    expect(messageText(state, 0)).toBe("first");
    expect(messageText(state, 1)).toBe("second");
  });

  it("returns the same state for an item that changes nothing", () => {
    const state = run([draft(0, textPart(0, 0, "abc"))]);
    expect(reduce(state, draft(0, textPart(0, 1, "bc")))).toBe(state);
    expect(reduce(state, { kind: "other", wireKind: "future" })).toBe(state);
  });

  it("advances the cursor over events it does not read, and keeps the turns", () => {
    const before = run([event(1, turnStarted(TURN))]);
    const state = reduce(before, event(9, { kind: "other", wireKind: "cwd_changed" }));
    expect(state.lastSeq).toBe(9);
    expect(state.turns).toBe(before.turns);
    const ignored = reduce(state, event(10, fixtureEvent("shell_started", 10).event));
    expect(ignored.turns).toBe(before.turns);
  });
});

describe("reasoning and tools", () => {
  it("appends reasoning and keeps the newest title", () => {
    const state = run([
      draft(0, { kind: "reasoning", offset: 0, delta: "**Plan**\n" }),
      draft(0, { kind: "reasoning", offset: 9, delta: "look at du", title: "Plan" }),
      draft(0, { kind: "reasoning", offset: 19, delta: " output" }),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.reasoning.text).toBe("**Plan**\nlook at du output");
    expect(turn?.title).toBe("Plan");
    expect(turn?.started).toBe(true);
  });

  it("marks the end of the first thought at the first answer after reasoning", () => {
    const thinking = [
      event(1, promptQueued(TURN, "Go.")),
      event(2, turnStarted(TURN), at(0)),
      draft(2, { kind: "reasoning", offset: 0, delta: "Checking 97 first." }),
    ];
    expect(run(thinking).turns.get(TURN)?.thoughtEndedAt).toBeUndefined();
    const answered = run([
      ...thinking,
      event(3, messageUpdated(TURN, 0, 0, "Only 97"), at(9)),
      event(4, messageUpdated(TURN, 0, 7, " is prime."), at(10)),
    ]);
    expect(answered.turns.get(TURN)?.thoughtEndedAt).toBe(AT_MS + 9_000);
    // No reasoning, no thought to end.
    const plain = run([
      event(1, promptQueued(TURN, "Go.")),
      event(2, turnStarted(TURN), at(0)),
      event(3, messageUpdated(TURN, 0, 0, "Hi"), at(1)),
    ]);
    expect(plain.turns.get(TURN)?.thoughtEndedAt).toBeUndefined();
  });

  it("clears tool input drafts when the call starts, drops older ones, and records the result", () => {
    const input: DraftPart = { kind: "tool_input", call: 0, tool: "apply_patch", bytes: 2300 };
    const writing = run([draft(1, input)]);
    expect(writing.turns.get(TURN)?.toolInputs.get(0)).toEqual({
      tool: "apply_patch",
      bytes: 2300,
    });

    const started = run(
      [
        event(2, toolCallStarted(TURN, "call_1", "shell", { command: "ls -la\nmore" }), at(1)),
        draft(1, { ...input, bytes: 2400 }),
      ],
      writing,
    );
    const turn = started.turns.get(TURN);
    expect(turn?.toolInputs.size).toBe(0);
    expect(turn?.tools.get("call_1")).toMatchObject({
      tool: "shell",
      summary: "ls -la",
      tail: "",
      bytes: 0,
      done: false,
      startedAt: AT_MS + 1000,
    });

    const done = run(
      [
        event(3, {
          kind: "tool_call_output_updated",
          turn_id: TURN,
          call_id: "call_1",
          tail: "ok\n",
          bytes: 3,
        }),
        event(
          4,
          {
            ...toolCallCompleted(TURN, "call_1", "ok\n"),
            is_error: true,
            exit_code: -1,
            refusal: "efr's config (floor)",
            diff: "--- a/x\n+++ b/x\n",
            left_running: true,
          },
          at(39),
        ),
      ],
      started,
    );
    expect(done.turns.get(TURN)?.tools.get("call_1")).toEqual({
      callId: "call_1",
      tool: "shell",
      summary: "ls -la",
      tail: "ok\n",
      bytes: 3,
      done: true,
      isError: true,
      exitCode: -1,
      output: "ok\n",
      refusal: "efr's config (floor)",
      diff: "--- a/x\n+++ b/x\n",
      leftRunning: true,
      startedAt: AT_MS + 1000,
      endedAt: AT_MS + 39_000,
    });
  });

  it("keeps the turn object when an output update repeats the same tail", () => {
    const update: Event = {
      kind: "tool_call_output_updated",
      turn_id: TURN,
      call_id: "c",
      tail: "x",
      bytes: 1,
    };
    const state = run([event(1, toolCallStarted(TURN, "c", "shell")), event(2, update)]);
    const again = reduce(state, event(3, update));
    expect(again.turns).toBe(state.turns);
    expect(again.lastSeq).toBe(3);
  });
});

/** A `web_call_started` event of `action`, with its query or its page. */
function webStarted(
  callId: string,
  action: "search" | "open" | "find",
  query?: string,
  url?: string,
): Event {
  const body: Event = { kind: "web_call_started", turn_id: TURN, call_id: callId, action };
  if (query !== undefined) {
    Reflect.set(body, "query", query);
  }
  if (url !== undefined) {
    Reflect.set(body, "url", url);
  }
  return body;
}

describe("web search", () => {
  it("makes a tool block of a search and of an opened page, in the order of their starts", () => {
    const state = run([
      event(1, turnStarted(TURN), at(0)),
      event(2, webStarted("w1", "search", "rust 1.95"), at(1)),
      event(3, webStarted("w2", "open", undefined, "https://www.example.com/a"), at(2)),
      event(
        4,
        {
          kind: "web_call_completed",
          turn_id: TURN,
          call_id: "w1",
          action: "search",
          query: "rust 1.95",
          results: [{ url: "https://example.com/1" }, { url: "https://example.com/2" }],
        },
        at(7),
      ),
      event(
        5,
        {
          kind: "web_call_completed",
          turn_id: TURN,
          call_id: "w2",
          action: "open",
          url: "https://www.example.com/a",
          error: "too_many_requests",
        },
        at(3),
      ),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.parts).toEqual([
      { kind: "tool", callId: "w1" },
      { kind: "tool", callId: "w2" },
    ]);
    expect(turn?.tools.get("w1")).toMatchObject({
      tool: "web",
      summary: "rust 1.95",
      done: true,
      isError: false,
      startedAt: AT_MS + 1000,
      endedAt: AT_MS + 7000,
      web: { action: "search", query: "rust 1.95", results: 2, error: undefined },
    });
    expect(turn?.tools.get("w2")).toMatchObject({
      done: true,
      isError: true,
      web: { action: "open", url: "https://www.example.com/a", error: "too_many_requests" },
    });
  });

  it("makes no block of a find, and takes an end whose start it missed", () => {
    const state = run([
      event(1, webStarted("w3", "find", undefined, "https://a.org/"), at(1)),
      event(
        2,
        { kind: "web_call_completed", turn_id: TURN, call_id: "w4", action: "search", query: "q" },
        at(2),
      ),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.tools.has("w3")).toBe(false);
    expect(turn?.tools.get("w4")).toMatchObject({
      done: true,
      startedAt: undefined,
      web: { action: "search", query: "q", results: undefined },
    });
  });

  it("drops the block of a step that started without its action and ended as a find", () => {
    // OpenAI names the action of a step only at its end, so every step starts as a
    // search without a query.
    const state = run([
      event(1, webStarted("w5", "search"), at(1)),
      event(2, webStarted("w6", "search"), at(2)),
      event(
        3,
        {
          kind: "web_call_completed",
          turn_id: TURN,
          call_id: "w5",
          action: "find",
          url: "https://a.org/",
          pattern: "Proton",
        },
        at(3),
      ),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.tools.has("w5")).toBe(false);
    expect(turn?.parts).toEqual([{ kind: "tool", callId: "w6" }]);
  });
});

describe("prompts, steers and turn ends", () => {
  it("keeps the parts of a turn in the order they came", () => {
    const state = run([
      event(1, promptQueued(TURN, "hi", "phone"), at(0)),
      event(2, turnStarted(TURN), at(1)),
      draft(2, textPart(0, 0, "a")),
      event(3, toolCallStarted(TURN, "t", "shell", { command: "ls" })),
      event(4, approvalRequested(TURN, "t", "run ls")),
      event(5, { kind: "turn_steered", turn_id: TURN, text: "also check /tmp" }, at(5)),
      event(6, messageCompleted(TURN, 1, "b")),
      event(7, messageCompleted(TURN, 0, "a")),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.prompt).toEqual({
      text: "hi",
      origin: "phone",
      commandId: `cmd-${TURN}`,
      at: AT_MS,
    });
    expect(turn?.parts).toEqual([
      { kind: "message", index: 0 },
      { kind: "tool", callId: "t" },
      { kind: "approval", callId: "t" },
      { kind: "steer", seq: 5 },
      { kind: "message", index: 1 },
    ]);
    expect(turn?.steers.get(5)).toEqual({
      seq: 5,
      text: "also check /tmp",
      at: AT_MS + 5000,
      status: "sent",
      resent: false,
    });
    expect(turn?.startedAt).toBe(AT_MS + 1000);
    expect(turn?.cwd).toBe("/home/me");
    expect(runningTurn(state)?.turnId).toBe(TURN);
  });

  it("tells a queued prompt, a running turn and a withdrawn prompt apart", () => {
    const queued = run([event(1, promptQueued(TURN, "next", "phone"))]);
    const turn = queued.turns.get(TURN);
    expect(turn !== undefined && isQueued(turn)).toBe(true);
    expect(runningTurn(queued)).toBeUndefined();
    const withdrawn = reduce(
      queued,
      event(2, { kind: "prompt_withdrawn", turn_id: TURN, origin: "phone" }),
    );
    expect(withdrawn.turns.get(TURN)?.end?.outcome).toBe("withdrawn");
  });

  it("follows each steer: delivered, withdrawn, and resent as a prompt", () => {
    const next = "019a9b1c-3d00-7a10-8b20-000000000099";
    const state = run([
      event(1, turnStarted(TURN)),
      event(2, { kind: "turn_steered", turn_id: TURN, text: "one" }),
      event(3, { kind: "turn_steered", turn_id: TURN, text: "two" }),
      event(4, { kind: "turn_steered", turn_id: TURN, text: "three" }),
      event(5, { kind: "steering_delivered", turn_id: TURN, steers: [2] }),
      event(6, { kind: "steering_withdrawn", turn_id: TURN, steers: [3], origin: "phone" }),
      event(7, { kind: "turn_interrupt_requested", turn_id: TURN, origin: "phone" }),
      event(8, { kind: "turn_interrupted", turn_id: TURN }),
      event(9, { ...promptQueued(next, "four"), steers: [4] }),
    ]);
    const steers = state.turns.get(TURN)?.steers;
    expect([...(steers?.values() ?? [])].map((steer) => [steer.status, steer.resent])).toEqual([
      ["delivered", false],
      ["withdrawn", false],
      ["sent", true],
    ]);
    expect(state.turns.get(TURN)?.interruptedBy).toBe("phone");
  });

  it("records how a turn ended, with its context, its error and its stop", () => {
    const failed = run([
      event(1, turnStarted(TURN)),
      draft(1, { kind: "context", tokens: 10, limit: 100, window: 200 }),
      draft(1, { kind: "compacting", trigger: "auto" }),
    ]);
    expect(failed.context).toEqual({ tokens: 10, limit: 100, window: 200 });
    expect(failed.compacting).toBe(true);
    const lighter = reduce(
      failed,
      draft(1, { kind: "context", tokens: 4, limit: 100, window: 200 }),
    );
    expect(lighter.compacting).toBe(false);
    expect(reduce(lighter, draft(1, { kind: "context", tokens: 4, limit: 100, window: 200 }))).toBe(
      lighter,
    );
    const ended = reduce(
      lighter,
      event(
        2,
        {
          kind: "turn_failed",
          turn_id: TURN,
          error: { code: "internal", message: "The provider failed." },
          context: { tokens: 5, limit: 100, window: 200 },
        },
        at(22),
      ),
    );
    expect(ended.context?.tokens).toBe(5);
    expect(ended.turns.get(TURN)?.end).toEqual({
      outcome: "failed",
      at: AT_MS + 22_000,
      context: { tokens: 5, limit: 100, window: 200 },
      error: "The provider failed.",
      stop: undefined,
      usage: undefined,
    });

    const stopped = run([
      event(1, { ...turnCompleted(TURN), stop: { reason: "max_tokens" } }),
      event(2, { ...turnCompleted("other"), stop: { reason: "end_turn" } }),
    ]);
    expect(stopped.turns.get(TURN)?.end?.stop).toBe("max_tokens");
    expect(stopped.turns.get("other")?.end?.stop).toBeUndefined();
  });
});

describe("approvals", () => {
  it("holds a question with its facts, from the fixtures", () => {
    const state = run([item(rawEvent("approval_requested", 1))]);
    expect(findApproval(state, CALL)).toMatchObject({
      summary: "run `journalctl --vacuum-size=500M` as root",
      interactive: true,
      localOnly: false,
      status: "pending",
      modelReason: "the user asked for the report in Documents",
      askedAt: Date.parse("2026-10-26T12:00:00Z"),
      expiresAt: Date.parse("2026-10-26T12:02:00Z"),
    });
    expect(findApproval(state, CALL)?.diffPreview).toContain("+SystemMaxUse=500M");
    expect(pendingApprovals(state)).toHaveLength(1);

    const local = run([item(rawEvent("approval_requested_local_only", 1))]);
    expect(pendingApprovals(local)[0]?.localOnly).toBe(true);

    const reason = run([item(rawEvent("approval_requested_reason", 1))]);
    expect(pendingApprovals(reason)[0]?.reason).toEqual(expect.any(String));
  });

  it("records each answer, who gave it and when; the first answer wins", () => {
    for (const [decision, status] of [
      ["deny", "denied"],
      ["allow", "allowed"],
      ["allow_always", "allowed"],
    ] as const) {
      const state = run([
        event(1, approvalRequested(TURN, "a")),
        event(2, approvalResolved(TURN, "a", decision, "shell"), at(3)),
        event(3, { kind: "approval_expired", turn_id: TURN, call_id: "a" }),
      ]);
      expect(findApproval(state, "a")).toMatchObject({
        status,
        decision,
        answeredBy: "shell",
        closedAt: AT_MS + 3000,
      });
      expect(pendingApprovals(state)).toEqual([]);
    }
  });

  it("tells an expiry from an expiry while away", () => {
    const state = run([
      event(1, approvalRequested(TURN, "b")),
      event(2, approvalRequested(TURN, "c")),
      event(3, { kind: "approval_expired", turn_id: TURN, call_id: "b" }),
      event(4, { kind: "approval_expired", turn_id: TURN, call_id: "c", away: true }),
    ]);
    expect(findApproval(state, "b")?.status).toBe("expired");
    expect(findApproval(state, "c")?.status).toBe("expired_away");
  });

  it("expires a question that is open when its turn ends", () => {
    const state = run([
      event(1, turnStarted(TURN)),
      event(2, approvalRequested(TURN, "a")),
      event(3, { kind: "turn_interrupted", turn_id: TURN }, at(8)),
    ]);
    expect(findApproval(state, "a")).toMatchObject({ status: "expired", closedAt: AT_MS + 8000 });
    expect(runningTurn(state)).toBeUndefined();
  });

  it("ignores an answer to a question it never saw", () => {
    const state = run([event(1, approvalResolved(TURN, "x", "allow"))]);
    expect(state.turns.get(TURN)?.approvals.size).toBe(0);
  });

  it("settles a pending question that a snapshot misses, unless the conversation waits", () => {
    const held = run([event(1, approvalRequested(TURN, CALL))]);
    const waiting = reduce(held, snapshotItem(CONVERSATION, "awaiting_approval", [], 40));
    expect(findApproval(waiting, CALL)?.status).toBe("pending");
    expect(waiting.lastSeq).toBe(40);

    const idle = reduce(held, snapshotItem(CONVERSATION, "idle", [], 40));
    expect(findApproval(idle, CALL)?.status).toBe("settled");

    const answered = reduce(
      held,
      snapshotItem(
        CONVERSATION,
        "idle",
        [
          envelope(30, approvalRequested(TURN, CALL)),
          envelope(31, approvalResolved(TURN, CALL, "deny")),
        ],
        40,
      ),
    );
    expect(findApproval(answered, CALL)).toMatchObject({ status: "denied", answeredBy: "phone" });
  });
});

describe("snapshots", () => {
  it("rebuilds from the events, seeds the live message and keeps the summary", () => {
    const state = reduce(
      EMPTY_STREAM,
      snapshotItem(
        CONVERSATION,
        "running",
        [envelope(41, turnStarted(TURN)), envelope(42, messageUpdated(TURN, 0, 12, "a gap"))],
        42,
        {
          turn_id: TURN,
          after_seq: 42,
          index: 0,
          text: "The journal a gap and more",
          text_bytes: 26,
          reasoning: "**Check**",
          reasoning_title: "Check",
        },
      ),
    );
    expect(state.lastSeq).toBe(42);
    expect(messageText(state)).toBe("The journal a gap and more");
    expect(state.turns.get(TURN)?.title).toBe("Check");
    expect(state.turns.get(TURN)?.reasoning.text).toBe("**Check**");
    expect(state.summary?.status).toBe("running");
  });

  it("keeps the text the app held beyond the snapshot", () => {
    const held = run([draft(0, textPart(0, 0, "Hello wor")), draft(0, textPart(0, 9, "ld"))]);
    const state = reduce(
      held,
      snapshotItem(CONVERSATION, "running", [envelope(7, messageUpdated(TURN, 0, 0, "Hello"))], 7),
    );
    expect(messageText(state)).toBe("Hello world");
    expect(state.turns.get(TURN)?.messages.get(0)?.generation).toBe(0);
  });

  it("keeps older turns, the prompt and the first parts that the window does not hold", () => {
    const older = "019a9b1c-3d00-7a10-8b20-000000000003";
    const held = run([
      event(1, messageCompleted(older, 0, "Old.")),
      event(2, promptQueued(TURN, "why is the disk full")),
      event(3, turnStarted(TURN)),
      event(4, messageCompleted(TURN, 0, "a")),
    ]);
    const state = reduce(held, item(rawItem("snapshot_live")));
    expect(state.order).toEqual([older, TURN]);
    expect(messageText(state, 0, older)).toBe("Old.");
    const turn = state.turns.get(TURN);
    expect(turn?.prompt?.text).toBe("why is the disk full");
    expect(turn?.parts).toEqual([
      { kind: "message", index: 0 },
      { kind: "message", index: 1 },
    ]);
    expect(turn?.started).toBe(true);
    expect(state.lastSeq).toBe(42);
  });

  it("keeps the link state across a snapshot", () => {
    const live = withLink(EMPTY_STREAM, "live");
    expect(withLink(live, "live")).toBe(live);
    expect(reduce(live, snapshotItem(CONVERSATION, "idle", [], 3)).link).toBe("live");
  });
});

describe("the model of a turn", () => {
  it("takes the model, the account and the effort from the settings of its start", () => {
    const started: Event = {
      ...turnStarted(TURN),
      settings: {
        mode: "auto",
        model: "gpt-6.1-sol",
        provider: "openai-subscription.b",
        default_effort: "medium",
      },
    };
    const turn = run([event(1, started)]).turns.get(TURN);
    expect(turn?.model).toBe("gpt-6.1-sol");
    expect(turn?.provider).toBe("openai-subscription.b");
    // The turn sent no effort: the model's default stands for it.
    expect(turn?.effort).toBe("medium");
    const sent: Event = {
      ...turnStarted(TURN),
      settings: { mode: "auto", model: "claude-opus-5-5", effort: "high", default_effort: "low" },
    };
    expect(run([event(1, sent)]).turns.get(TURN)?.effort).toBe("high");
  });

  it("follows a model_switched to the new model and account", () => {
    const state = run([
      event(1, {
        ...turnStarted(TURN),
        settings: { mode: "cautious", model: "gpt-6.1-sol", provider: "openai-subscription" },
      }),
      event(2, {
        kind: "model_switched",
        turn_id: TURN,
        from: { model: "gpt-6.1-sol", provider: "openai-subscription", effort: "medium" },
        to: { model: "gpt-6.1-sol", provider: "openai-subscription.b", effort: "high" },
      }),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.provider).toBe("openai-subscription.b");
    expect(turn?.effort).toBe("high");
    expect(turn?.switched).toEqual({
      from: { model: "gpt-6.1-sol", provider: "openai-subscription", effort: "medium" },
      to: { model: "gpt-6.1-sol", provider: "openai-subscription.b", effort: "high" },
      compacted: false,
    });
  });

  it("marks the switch compacted when the turn compacts before anything else", () => {
    const switched: Event = {
      kind: "model_switched",
      turn_id: TURN,
      from: { model: "claude-opus-5-5" },
      to: { model: "gpt-5.5", effort: "medium" },
    };
    const compacted: Event = {
      kind: "conversation_compacted",
      compaction_id: "019a9b1c-3d00-7a10-8b20-0000000000c1",
      kept_turns: 1,
      limit: 100,
      model: "gpt-5.5",
      through_turn: TURN,
      tokens_after: 10,
      tokens_before: 90,
      trigger: "auto",
      turn_id: TURN,
      window: 100,
    };
    const first = run([event(1, turnStarted(TURN)), event(2, switched), event(3, compacted)]);
    expect(first.turns.get(TURN)?.switched?.compacted).toBe(true);
    // A compaction later in the turn is not the cost of the switch.
    const later = run([
      event(1, turnStarted(TURN)),
      event(2, switched),
      event(3, messageCompleted(TURN, 0, "a")),
      event(4, compacted),
    ]);
    expect(later.turns.get(TURN)?.switched?.compacted).toBe(false);
  });

  it("keeps the cause of a turn whose account is out", () => {
    const accountOut = {
      provider: "openai-subscription",
      model: "gpt-6.1",
      reached: { kind: "usage" as const },
      others: [{ provider: "openai-subscription.b", state: "ready" as const }],
    };
    const state = run([
      event(1, turnStarted(TURN)),
      event(2, {
        kind: "turn_failed",
        turn_id: TURN,
        error: { code: "busy", message: "the ChatGPT plan reached its usage limit" },
        account_out: accountOut,
      }),
    ]);
    expect(state.turns.get(TURN)?.end?.accountOut).toEqual(accountOut);
    expect(state.turns.get(TURN)?.end?.error).toBe("the ChatGPT plan reached its usage limit");
  });

  it("keeps the turn object when a start says nothing new", () => {
    const once = run([event(1, turnStarted(TURN), at(1))]);
    const twice = reduce(once, event(2, turnStarted(TURN), at(1)));
    expect(twice.turns.get(TURN)).toBe(once.turns.get(TURN));
  });
});

describe("underlay", () => {
  it("puts cached turns under what the subscription gave, and changes nothing without them", () => {
    const older = "019a9b1c-3d00-7a10-8b20-000000000003";
    const current = run([event(10, turnStarted(TURN)), draft(10, textPart(0, 0, "Hi"))]);
    expect(underlay(current, [])).toBe(current);
    const state = underlay(current, [
      envelope(1, messageCompleted(older, 0, "Old.")),
      envelope(2, turnStarted(TURN)),
    ]);
    expect(state.order).toEqual([older, TURN]);
    expect(messageText(state)).toBe("Hi");
    expect(state.lastSeq).toBe(10);

    const cold = underlay(EMPTY_STREAM, [envelope(1, messageCompleted(older, 0, "Old."))]);
    expect(cold.lastSeq).toBe(1);
    expect(cold.loaded).toBe(true);
  });
});

describe("attachments", () => {
  const shot: Attachment = {
    id: "a1",
    name: "shot.png",
    media_type: "image/png",
    bytes: 2_180_000,
    sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    kind: { kind: "image", width: 3840, height: 2160 },
    origin: { kind: "path", path: "/home/me/shot.png" },
  };
  const later = "019a9b1c-3d00-7a10-8b20-000000000003";

  it("keeps the files of a prompt and the ones that its model reads only as a path", () => {
    const state = run([
      event(1, { ...promptQueued(TURN, "look"), attachments: [shot] }),
      event(2, { ...turnStarted(TURN), unread_attachments: ["a1"] }),
    ]);
    expect(state.turns.get(TURN)?.prompt).toMatchObject({ attachments: [shot], unread: ["a1"] });
    expect(state.attachmentNames).toEqual(new Map([["a1", "shot.png"]]));
    const plain = run([event(1, promptQueued(TURN, "look")), event(2, turnStarted(TURN))]);
    expect(plain.turns.get(TURN)?.prompt?.attachments).toBeUndefined();
    expect(plain.turns.get(TURN)?.prompt?.unread).toBeUndefined();
  });

  it("puts the image of a tool call on the call", () => {
    const state = run([
      event(1, toolCallStarted(TURN, CALL, "read_file", { path: "shot.png" })),
      event(2, { ...toolCallCompleted(TURN, CALL), attachments: [shot] }),
    ]);
    expect(state.turns.get(TURN)?.tools.get(CALL)?.attachments).toEqual([shot]);
  });

  it("marks withheld attachments for the conversation and puts the line in its turn", () => {
    const withheld: Event = {
      kind: "attachments_withheld",
      turn_id: later,
      attachments: ["a1"],
      reason: "refused",
    };
    const state = run([
      event(1, { ...promptQueued(TURN, "look"), attachments: [shot] }),
      event(5, withheld),
    ]);
    expect(state.withheld).toEqual(new Set(["a1"]));
    expect(state.turns.get(later)?.parts).toEqual([{ kind: "withheld", seq: 5 }]);
    expect(state.turns.get(later)?.withheld.get(5)).toEqual({
      attachments: ["a1"],
      reason: "refused",
    });
    const noTurn = run([event(5, { ...withheld, turn_id: null })]);
    expect(noTurn.withheld).toEqual(new Set(["a1"]));
    expect(noTurn.order).toEqual([]);
  });

  it("keeps the names and the withheld marks of older history under a snapshot", () => {
    const current = reduce(
      EMPTY_STREAM,
      snapshotItem(CONVERSATION, "idle", [envelope(9, turnStarted(later))], 9),
    );
    const paged = underlay(current, [
      envelope(1, { ...promptQueued(TURN, "look"), attachments: [shot] }),
      envelope(2, { kind: "attachments_withheld", attachments: ["a1"], reason: "budget" }),
    ]);
    expect(paged.attachmentNames.get("a1")).toBe("shot.png");
    expect(paged.withheld.has("a1")).toBe(true);
  });
});

describe("the history cursor", () => {
  it("comes from the last snapshot, and a page of history under it keeps it", () => {
    expect(EMPTY_STREAM.historyCursor).toBeUndefined();
    const window = snapshotItem(CONVERSATION, "idle", [envelope(5, turnStarted(TURN))], 5);
    if (window.kind !== "snapshot") {
      throw new Error("not a snapshot");
    }
    const windowed = reduce(EMPTY_STREAM, { ...window, history_cursor: "c5" });
    expect(windowed.historyCursor).toBe("c5");
    const older = "019a9b1c-3d00-7a10-8b20-000000000003";
    const paged = underlay(windowed, [envelope(1, messageCompleted(older, 0, "Old."))]);
    expect(paged.order).toEqual([older, TURN]);
    expect(paged.historyCursor).toBe("c5");
    // A window that starts at the first event has no older history.
    expect(reduce(EMPTY_STREAM, snapshotItem(CONVERSATION, "idle", [], 0)).historyCursor).toBe(
      null,
    );
  });
});

/** The `tool_call_completed` event of fixture `events/<name>.json`, as the app decodes it. */
function callEnd(name: string, overrides: object = {}): EventOf<"tool_call_completed"> {
  const decoded = fixtureEvent(name, 3, overrides).event;
  if (decoded.kind !== "tool_call_completed") {
    throw new Error(`fixture ${name} decodes as ${decoded.kind}`);
  }
  return decoded;
}

// The members that the terminal's lanes read (0.0.16). The app shows none of them yet:
// it reads each event as before and keeps its cursor.
describe("the members of the lanes", () => {
  const started = [event(1, turnStarted(TURN)), event(2, toolCallStarted(TURN, CALL, "shell"))];

  it("ends a call whose end carries a proof and a quiet probe", () => {
    const quiet = callEnd("tool_call_completed_quiet");
    expect(quiet.proof).toBe("unchanged");
    expect(quiet.quiet).toBe(true);
    const state = run([...started, event(3, quiet)]);
    // A quiet probe stays an error with its exit code.
    expect(state.turns.get(TURN)?.tools.get(CALL)).toMatchObject({
      done: true,
      isError: true,
      exitCode: 1,
      output: "",
    });
    expect(state.lastSeq).toBe(3);

    const unchanged = callEnd("tool_call_completed_unchanged");
    expect(unchanged.proof).toBe("unchanged");
    expect(unchanged.quiet).toBeUndefined();
    expect(
      run([...started, event(3, unchanged)])
        .turns.get(TURN)
        ?.tools.get(CALL),
    ).toMatchObject({ done: true, isError: false, exitCode: 0 });
  });

  it("reads a proof that it does not know as unknown and still ends the call", () => {
    const future = callEnd("tool_call_completed_unchanged", { proof: "a_later_reason" });
    expect(future.proof).toBe("unknown");
    const state = run([...started, event(3, future)]);
    expect(state.turns.get(TURN)?.tools.get(CALL)?.done).toBe(true);
  });

  it("reads an uncounted file in the changes of a call and of a turn", () => {
    const call = callEnd("tool_call_completed");
    expect(call.changes?.files).toContainEqual({
      path: "~/.config/app/settings.ini",
      kind: "modified",
      added: 0,
      removed: 0,
      uncounted: true,
    });
    const state = run([...started, event(3, call), item(rawEvent("turn_completed", 4))]);
    const turn = state.turns.get(TURN);
    expect(turn?.tools.get(CALL)?.done).toBe(true);
    expect(turn?.end?.outcome).toBe("completed");
    expect(state.lastSeq).toBe(4);
  });

  it("names a shell call by its command when its input holds a purpose", () => {
    expect(fixtureEvent("tool_call_started", 2).event).toMatchObject({
      input: { purpose: "find what fills /var/log" },
    });
    const state = run([event(1, turnStarted(TURN)), item(rawEvent("tool_call_started", 2))]);
    expect(state.turns.get(TURN)?.tools.get(CALL)?.summary).toBe("du -sh /var/log/*");
    expect(inputSummary("shell", { command: "rg -n steer", purpose: "find the steer code" })).toBe(
      "rg -n steer",
    );
  });

  it("skips a thought_ended with no error and keeps its turn", () => {
    const thinking = run([
      event(1, turnStarted(TURN)),
      draft(1, { kind: "reasoning", offset: 0, delta: "**Reading the journal sizes**\n" }),
    ]);
    let state = thinking;
    let seq = 1;
    for (const name of ["thought_ended", "thought_ended_words"]) {
      seq += 1;
      expect(fixtureEvent(name, seq).event.kind).toBe("thought_ended");
      state = reduce(state, item(rawEvent(name, seq)));
      expect(state.lastSeq).toBe(seq);
    }
    expect(state.turns).toBe(thinking.turns);
    expect(state.turns.get(TURN)?.thoughtEndedAt).toBeUndefined();
  });
});

/** The undo facts of the turn end of fixture `events/<name>.json`, as the app decodes it. */
function undoOf(name: string): TurnUndoInfo | null | undefined {
  const decoded = fixtureEvent(name, 2).event;
  if (
    decoded.kind !== "turn_completed" &&
    decoded.kind !== "turn_failed" &&
    decoded.kind !== "turn_interrupted"
  ) {
    throw new Error(`fixture ${name} decodes as ${decoded.kind}`);
  }
  return decoded.undo;
}

// The members of safety and undo (0.0.17). The app shows none of them: a phone prompt
// never takes the mode of the conversation and never sends `default_mode`, and the app has
// no row for the files of another program. It reads each event as before.
describe("the members of safety and undo", () => {
  it("shows the mode that a turn ran in, not the mode of the conversation", () => {
    expect(fixtureEvent("turn_started", 1).event).toMatchObject({
      settings: { mode: "cautious", mode_pick: "auto" },
    });
    expect(run([item(rawEvent("turn_started", 1))]).turns.get(TURN)?.mode).toBe("cautious");
    // A local prompt with no mode runs a pick of full as auto.
    const carried = rawEvent("turn_started", 1, {
      settings: { mode: "auto", model: "gpt-5.4", mode_pick: "full" },
    });
    expect(run([item(carried)]).turns.get(TURN)?.mode).toBe("auto");
  });

  it("shows a prompt that asks for the config's mode as any other prompt", () => {
    expect(fixtureEvent("prompt_queued", 1).event).toMatchObject({
      settings: { default_mode: true },
    });
    const state = run([item(rawEvent("prompt_queued", 1))]);
    expect(state.turns.get(TURN)?.prompt).toMatchObject({
      text: "why is the disk full",
      origin: "shell",
    });
    expect(state.lastSeq).toBe(1);
  });

  it.each(["completed", "failed", "interrupted"] as const)(
    "ends a turn that is %s and keeps the files of another program in the decoded event",
    (outcome) => {
      const name = `turn_${outcome}`;
      expect(undoOf(name)?.other_files).toEqual({ files: 2, first: "docs/shot.png" });
      const state = run([event(1, turnStarted(TURN)), item(rawEvent(name, 2))]);
      expect(state.turns.get(TURN)?.end?.outcome).toBe(outcome);
      expect(state.lastSeq).toBe(2);
    },
  );
});

describe("the fixtures", () => {
  it("reads every event fixture without a throw", () => {
    let state = EMPTY_STREAM;
    let seq = 0;
    for (const path of Object.keys(events).sort()) {
      seq += 1;
      const name = path.slice(path.lastIndexOf("/") + 1, -".json".length);
      state = reduce(state, item(rawEvent(name, seq)));
    }
    expect(state.lastSeq).toBe(seq);
  });
});

describe("inputSummary", () => {
  it("names the command, the path or the first line", () => {
    expect(inputSummary("shell", { command: "cargo test\n--all" })).toBe("cargo test");
    expect(inputSummary("shell", { command: ["git", "status"] })).toBe("git status");
    expect(inputSummary("read_file", { path: "src/main.rs" })).toBe("src/main.rs");
    expect(inputSummary("apply_patch", "\n*** Begin Patch\n")).toBe("*** Begin Patch");
    expect(inputSummary("mystery", { n: 1 })).toBe("mystery");
    expect(inputSummary("shell", { command: "x".repeat(500) })).toHaveLength(200);
  });
});

describe("properties", () => {
  const anyText = fc.string({ unit: "binary", maxLength: 300 });

  it("any chunking and any drop pattern ends with the completed text", () => {
    fc.assert(
      fc.property(
        anyText,
        fc.array(fc.nat(), { maxLength: 40 }),
        fc.array(fc.constantFrom("draft", "update", "both", "drop"), { maxLength: 40 }),
        (whole, cuts, fates) => {
          const items: SubscribeItem[] = [event(1, turnStarted(TURN))];
          let seq = 1;
          chunked(whole, cuts).forEach((chunk, i) => {
            const fate = fates[i] ?? "both";
            if (fate === "draft" || fate === "both") {
              items.push(draft(seq, textPart(0, chunk.offset, chunk.delta)));
            }
            if (fate === "update" || fate === "both") {
              seq += 1;
              items.push(event(seq, messageUpdated(TURN, 0, chunk.offset, chunk.delta)));
            }
          });
          let state = EMPTY_STREAM;
          for (const next of items) {
            state = reduce(state, next);
            expect(whole.startsWith(messageText(state) ?? "")).toBe(true);
          }
          state = reduce(state, event(seq + 1, messageCompleted(TURN, 0, whole)));
          state = reduce(state, event(seq + 2, turnCompleted(TURN)));
          // A late draft after the end changes nothing.
          expect(reduce(state, draft(seq, textPart(0, 0, "x")))).toBe(state);
          expect(messageText(state)).toBe(whole);
          expect(state.turns.get(TURN)?.messages.get(0)?.final).toBe(true);
        },
      ),
    );
  });

  it("a stream without drops shows the whole text before the completed event", () => {
    fc.assert(
      fc.property(anyText, fc.array(fc.nat(), { maxLength: 40 }), (whole, cuts) => {
        let state = EMPTY_STREAM;
        for (const chunk of chunked(whole, cuts)) {
          state = reduce(state, draft(0, textPart(0, chunk.offset, chunk.delta)));
        }
        expect(messageText(state) ?? "").toBe(whole);
      }),
    );
  });

  it("an event replayed after a resubscribe changes nothing", () => {
    fc.assert(
      fc.property(anyText, fc.array(fc.nat(), { maxLength: 20 }), (whole, cuts) => {
        const updates = chunked(whole, cuts).map((chunk, i) =>
          event(i + 1, messageUpdated(TURN, 0, chunk.offset, chunk.delta)),
        );
        const once = run(updates);
        expect(run(updates, once)).toBe(once);
      }),
    );
  });
});

describe("the question of the model", () => {
  const QUESTION = "019a9b1c-3d00-7a10-8b20-0000000000a1";
  const asked = [
    event(1, turnStarted(TURN)),
    event(2, toolCallStarted(TURN, CALL, "ask_user", { question: "Which database?" })),
    event(3, userQuestionRequested(TURN, CALL, QUESTION), at(4)),
  ];

  it("waits on the row of its call", () => {
    const state = run(asked);
    const question = state.turns.get(TURN)?.tools.get(CALL)?.question;
    expect(question).toMatchObject({
      questionId: QUESTION,
      callId: CALL,
      turnId: TURN,
      question: "Which database should the tests use?",
      answer: { kind: "pending" },
      origin: undefined,
      askedAt: AT_MS + 4000,
    });
    expect(question?.options.map((option) => option.label)).toEqual([
      "Postgres 16",
      "SQLite",
      "both",
    ]);
    expect(pendingWaits(state).questions).toEqual([question]);
  });

  it("gives a row to a question whose call started before the window", () => {
    const state = run([
      event(1, turnStarted(TURN)),
      event(3, userQuestionRequested(TURN, CALL, QUESTION)),
    ]);
    const turn = state.turns.get(TURN);
    expect(turn?.tools.get(CALL)?.tool).toBe("ask_user");
    expect(turn?.parts).toContainEqual({ kind: "tool", callId: CALL });
  });

  it("reads each end, with the label of a picked option", () => {
    const end = (answer: Parameters<typeof userQuestionAnswered>[2], origin?: "phone") =>
      run([...asked, event(4, userQuestionAnswered(TURN, QUESTION, answer, origin))])
        .turns.get(TURN)
        ?.tools.get(CALL)?.question;
    const option = end({ kind: "replied", reply: { kind: "option", index: 1 } }, "phone");
    expect([option?.answer, option?.origin]).toEqual([
      { kind: "option", index: 1, label: "SQLite" },
      "phone",
    ]);
    expect(end({ kind: "replied", reply: { kind: "text", text: "port 5433" } })?.answer).toEqual({
      kind: "text",
      text: "port 5433",
    });
    expect(end({ kind: "replied", reply: { kind: "skipped" } })?.answer).toEqual({
      kind: "skipped",
    });
    expect(end({ kind: "unanswered", away: true })?.answer).toEqual({
      kind: "unanswered",
      away: true,
    });
    expect(end({ kind: "unanswered" })?.answer).toEqual({ kind: "unanswered", away: false });
    expect(end({ kind: "interrupted" })?.answer).toEqual({ kind: "interrupted" });
    expect(end({ kind: "unknown" })?.answer).toEqual({ kind: "interrupted" });
    expect(
      pendingWaits(
        run([...asked, event(4, userQuestionAnswered(TURN, QUESTION, { kind: "interrupted" }))]),
      ).questions,
    ).toEqual([]);
  });

  it("keeps the first end", () => {
    const first = userQuestionAnswered(TURN, QUESTION, {
      kind: "replied",
      reply: { kind: "skipped" },
    });
    const later = userQuestionAnswered(TURN, QUESTION, { kind: "unanswered" });
    const state = run([...asked, event(4, first), event(5, later)]);
    expect(state.turns.get(TURN)?.tools.get(CALL)?.question?.answer).toEqual({ kind: "skipped" });
  });

  it("ends as interrupted when its turn ends first", () => {
    const state = run([...asked, event(4, { kind: "turn_interrupted", turn_id: TURN })]);
    expect(state.turns.get(TURN)?.tools.get(CALL)?.question?.answer).toEqual({
      kind: "interrupted",
    });
    expect(pendingWaits(state).questions).toEqual([]);
  });

  it("closes when a snapshot misses its end and the conversation asks no more", () => {
    const held = run(asked);
    // The question ended in the gap, and the turn ran on past the window of 128 events.
    const later = [envelope(200, toolCallStarted(TURN, "other", "shell", { command: "ls" }))];
    for (const window of [later, []]) {
      const ended = reduce(held, runningSnapshot(undefined, window));
      expect(questionOf(ended)?.answer).toEqual({ kind: "interrupted" });
      expect(pendingWaits(ended).questions).toEqual([]);
      const waits = reduce(held, runningSnapshot("answer", window));
      expect(questionOf(waits)?.answer).toEqual({ kind: "pending" });
    }
  });
});

/** A snapshot of the running conversation with `window`, and with `attention`. */
function runningSnapshot(
  attention: "answer" | undefined,
  window: readonly EventEnvelope[],
): SubscribeItem {
  const snapshot = snapshotItem(CONVERSATION, "running", window, 200);
  if (snapshot.kind !== "snapshot" || attention === undefined) {
    return snapshot;
  }
  return { ...snapshot, conversation: { ...snapshot.conversation, attention } };
}

/** The question of the model of the call `CALL` of `TURN`. */
function questionOf(state: StreamState) {
  return state.turns.get(TURN)?.tools.get(CALL)?.question;
}
