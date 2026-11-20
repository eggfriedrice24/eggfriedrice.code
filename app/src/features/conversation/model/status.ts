// The words of the status line of a running turn, as efr's terminal says them
// (`writing apply_patch 2.3 KB`, `compacting context`). Pure, so each state has a test.

import type { StreamState, TurnView } from "@/lib/stream/reducer";
import { type ContextGauge, contextGauge, byteSize } from "./format";

/** The status line of a running turn. */
export interface TurnStatus {
  readonly text: string;
  /** The context gauge, while the turn has a count. */
  readonly gauge: ContextGauge | undefined;
}

/** What `turn` does now, in the conversation `state`. */
export function turnStatus(turn: TurnView | undefined, state: StreamState): TurnStatus {
  const gauge = state.context === undefined ? undefined : contextGauge(state.context);
  const withGauge = (text: string): TurnStatus => ({ text, gauge });
  if (turn !== undefined && !turn.started) {
    return { text: "waiting in the queue", gauge: undefined };
  }
  if (state.compacting) {
    return withGauge("compacting context");
  }
  for (const approval of turn?.approvals.values() ?? []) {
    if (approval.status === "pending") {
      return withGauge(approval.localOnly ? "waiting for you on your computer" : "waiting for you");
    }
  }
  const inputs = [...(turn?.toolInputs.values() ?? [])];
  const input = inputs[inputs.length - 1];
  if (input !== undefined) {
    return withGauge(`writing ${input.tool} ${byteSize(input.bytes)}`);
  }
  for (const call of turn?.tools.values() ?? []) {
    if (!call.done) {
      // A step of web search runs at the provider, as efr's terminal says it.
      if (call.web !== undefined) {
        return withGauge(call.web.action === "open" ? "opening" : "searching");
      }
      return withGauge(`running ${call.tool === "" ? "a tool" : call.tool}`);
    }
  }
  for (const message of turn?.messages.values() ?? []) {
    if (!message.final) {
      return withGauge("writing");
    }
  }
  if (turn !== undefined && turn.reasoning.text.length > 0) {
    return withGauge(turn.title === undefined ? "thinking" : `thinking: ${turn.title}`);
  }
  return withGauge("working");
}
