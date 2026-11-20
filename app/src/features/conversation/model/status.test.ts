import { describe, expect, it } from "vitest";

import type { DraftPart, Event, SubscribeItem } from "@/lib/protocol/wire";
import {
  approvalRequested,
  draftItem,
  eventItem,
  promptQueued,
  run,
  toolCallStarted,
  turnStarted,
} from "@/lib/stream/testing";
import { turnStatus } from "./status";

const TURN = "t";
let seq = 0;
const event = (body: Event): SubscribeItem => eventItem(++seq, body);
const draft = (part: DraftPart): SubscribeItem => draftItem(TURN, seq, part);

function statusAfter(...items: SubscribeItem[]): string {
  const state = run(items);
  return turnStatus(state.turns.get(TURN), state).text;
}

describe("turnStatus", () => {
  it("names what the running turn does now", () => {
    expect(statusAfter(event(promptQueued(TURN, "x", "phone")))).toBe("waiting in the queue");
    expect(statusAfter(event(turnStarted(TURN)))).toBe("working");
    expect(
      statusAfter(
        event(turnStarted(TURN)),
        draft({ kind: "reasoning", offset: 0, delta: "**Plan**", title: "Plan" }),
      ),
    ).toBe("thinking: Plan");
    expect(
      statusAfter(
        event(turnStarted(TURN)),
        draft({ kind: "text", index: 0, offset: 0, delta: "a" }),
      ),
    ).toBe("writing");
    expect(
      statusAfter(
        event(turnStarted(TURN)),
        draft({ kind: "tool_input", call: 0, tool: "apply_patch", bytes: 2_399 }),
      ),
    ).toBe("writing apply_patch 2.3 KB");
    expect(statusAfter(event(turnStarted(TURN)), event(toolCallStarted(TURN, "c", "shell")))).toBe(
      "running shell",
    );
    expect(
      statusAfter(
        event(turnStarted(TURN)),
        event({ ...approvalRequested(TURN, "c"), local_only: true }),
      ),
    ).toBe("waiting for you on your computer");
    expect(
      statusAfter(event(turnStarted(TURN)), draft({ kind: "compacting", trigger: "auto" })),
    ).toBe("compacting context");
    // A step of web search runs at the provider: the words of efr's terminal.
    const web = (action: "search" | "open"): Event => ({
      kind: "web_call_started",
      turn_id: TURN,
      call_id: `w-${action}`,
      action,
    });
    expect(statusAfter(event(turnStarted(TURN)), event(web("search")))).toBe("searching");
    expect(statusAfter(event(turnStarted(TURN)), event(web("open")))).toBe("opening");
  });

  it("carries the context gauge of the conversation", () => {
    const state = run([
      event(turnStarted(TURN)),
      draft({ kind: "context", tokens: 89_400, limit: 206_720, window: 0 }),
    ]);
    expect(turnStatus(state.turns.get(TURN), state).gauge?.text).toBe("ctx 43%");
  });
});
