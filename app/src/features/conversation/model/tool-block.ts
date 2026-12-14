// The words of a tool block (design 3.7 and the S-Tools sheet): the header (a verb in
// text_subtle and the subject in text_bright), the status (a glyph and a number, never
// colour alone), and the lines of the output.
//
// - The verb comes from the tool: `$` for a shell command, `read` for a file read,
//   `edit` for a file tool. Another tool shows its own name.
// - Done: `✓ 0 · 38s` (exit code and time). A read says how many lines it gave
//   (`✓ 61 lines`), and a read of an image its size (`✓ image 1920x1080`, S-Attach 7).
//   Failed: `✗ 101 · 9s`. A call that its turn left behind, such as at an interrupt,
//   failed too (`✗ 130` when efrd gave the code).
// - Collapsed, the block shows the last 3 lines of the output; expanded, the whole
//   output, at most 200 lines. Each line has a key from its byte offset in the whole
//   output, so a line keeps its view (and fades in only once) while the output grows.
// - While the call's approval waits, the status is "waiting for approval", with no
//   elapsed time; under a minute before the question expires, the seconds left. After
//   the answer only the status word changes (S-Tools): `allowed`, then the usual loader,
//   or `denied` or `expired`.
// - In auto (AU-Auto): "reviewing" with the braille cell while the reviewer judges the
//   exit of the call; "refused" when the reviewer or efr's own floor refused it; "did not
//   run" when no reviewer answered, or when the pause of the reviewer stopped the turn at
//   it. The line under the header (exit-words.ts) gives the verdict in efr's words.
// - With the reviewer off, a call that changed git settings that went to quarantine waits
//   for the answer whether to keep them (Q-Quarantine 1 to 6): the waiting card with "git
//   settings changed", then "kept", "left in quarantine", or "not answered · left in
//   quarantine" in text_muted, with the command as it was, because it ran. A call that
//   made a protected folder says "new protected folder", and both kinds say "2 protected
//   changes" (AP-Floor).
// - The word "error" in an output line is red (design: stderr "error" words).
// - A step of the provider's web search (TM-Web) has the verb `web` and the query, or
//   `open` and the page without `https://` and `www.`. Done: `✓ 10 results · 6s` (the
//   count only when the provider gives it) or `✓ 5s`. Failed: the reason in words, such
//   as `too many requests · 1s`. It has no output.

import type { Origin, WebAction, WebError } from "@/lib/protocol/generated";
import type {
  ApprovalStatus,
  ToolCallView,
  ToolInputView,
  WebStepView,
} from "@/lib/stream/reducer";
import { utf8Length } from "@/lib/stream/utf8";
import { between, clockTime, elapsed } from "./durations";
import { isNoAnswer, isRefused } from "./exit-words";
import { byteSize } from "./format";
import { quarantineAbout, type QuarantineAbout } from "./quarantine";

/** The lines of output of a collapsed block. */
export const TAIL_LINES = 3;

/** The most lines of output of an expanded block (design 3.7). */
export const MAX_OUTPUT_LINES = 200;

/** The tools that change files: their calls have a diff and show as an edit block. */
export const FILE_TOOLS: ReadonlySet<string> = new Set(["apply_patch", "edit", "write_file"]);

/** The header of a tool block. */
export interface ToolHeader {
  /** `$`, `read`, `edit`, or the tool's name. */
  readonly verb: string;
  readonly subject: string;
  /** A shell command wraps; a path or another subject is cut in the middle. */
  readonly wraps: boolean;
}

/** The header of `call`. */
export function toolHeader(call: Pick<ToolCallView, "tool" | "summary" | "web">): ToolHeader {
  if (call.web !== undefined) {
    return webHeader(call.web);
  }
  switch (call.tool) {
    case "shell":
      return { verb: "$", subject: call.summary, wraps: true };
    case "read_file":
      return { verb: "read", subject: call.summary, wraps: false };
    default:
      return {
        verb: FILE_TOOLS.has(call.tool) ? "edit" : call.tool === "" ? "tool" : call.tool,
        subject: call.summary === call.tool ? "" : call.summary,
        wraps: false,
      };
  }
}

/** The status of a tool block: what runs, or how it ended. */
export type ToolStatus =
  /** Its approval waits; `left` is the time left under a minute, such as `42s`. */
  | { readonly kind: "waiting"; readonly left: string | undefined }
  /** Its approval was allowed a moment ago, and it has no output yet. */
  | { readonly kind: "allowed" }
  | { readonly kind: "running"; readonly elapsed: string | undefined }
  | { readonly kind: "done"; readonly detail: string }
  | { readonly kind: "failed"; readonly detail: string }
  /** The reviewer judges its exit now (auto). */
  | { readonly kind: "reviewing" }
  /** It did not run: its approval was denied or expired, or efr refused its exit. */
  | { readonly kind: "closed"; readonly word: ClosedWord }
  /**
   * It ran and changed git settings or made protected folders that went to quarantine,
   * and efr asks whether to keep them (reviewer off, Q-Quarantine 1, AP-Floor): the
   * waiting card, "git settings changed" or "new protected folder".
   */
  | { readonly kind: "settings"; readonly about: QuarantineAbout }
  /** The quarantine question of the call has its answer (Q-Quarantine 3 and 6). */
  | {
      readonly kind: "quarantined";
      readonly word: QuarantineWord;
      readonly about: QuarantineAbout;
    };

/** The status word of a call that did not run. */
export type ClosedWord = "denied" | "expired" | "refused" | "did not run";

/** The status word of a call whose quarantine question has its answer. */
export type QuarantineWord = "kept" | "left in quarantine" | "not answered · left in quarantine";

/** The approval question of a call, as its tool block needs it. */
export interface ToolApproval {
  readonly status: ApprovalStatus;
  /** When it was answered or expired, in ms since the epoch. */
  readonly closedAt: number | undefined;
  /** The surface that answered. */
  readonly answeredBy: Origin | undefined;
}

/**
 * The status of `call` at `now`. `turnEnded` is true when its turn has ended. `left` is
 * the time left to answer its approval under a minute (`shortTimeLeft`).
 *
 * While its approval waits, the call is paused: it shows no loader and no elapsed time
 * (design R4 item 5, S-Tools). After an answer only the status word changes: `allowed`,
 * then the usual loader and exit code, or `denied` or `expired`. The time counts from
 * the answer, not from the start of the call.
 */
export function toolStatus(
  call: ToolCallView,
  turnEnded: boolean,
  now: number,
  approval?: ToolApproval,
  left?: string,
  stopped?: boolean,
): ToolStatus {
  if (call.web !== undefined) {
    return webStatus(call, call.web, turnEnded, now);
  }
  const quarantine = call.quarantine;
  if (quarantine !== undefined) {
    // The call ran; the status tells the question about its protected changes.
    const about = quarantineAbout(quarantine.changes);
    if (quarantine.answer === "kept") {
      return { kind: "quarantined", word: "kept", about };
    }
    if (quarantine.answer === "left") {
      return { kind: "quarantined", word: "left in quarantine", about };
    }
    if (quarantine.answer === "not_answered" || turnEnded) {
      return { kind: "quarantined", word: "not answered · left in quarantine", about };
    }
    return { kind: "settings", about };
  }
  switch (approval?.status) {
    case "denied":
      return { kind: "closed", word: "denied" };
    case "expired":
    case "expired_away":
      return { kind: "closed", word: "expired" };
    default:
      break;
  }
  const exit = call.exit;
  if (exit !== undefined && approval === undefined) {
    // In auto (AU-Auto): the reviewer judges, refuses, or gives no answer; after its
    // pause, the next action that needs it does not run and stops the turn.
    const judged = exit.judged;
    if (judged !== undefined && isRefused(judged)) {
      return { kind: "closed", word: isNoAnswer(judged) ? "did not run" : "refused" };
    }
    if (stopped === true || (judged === undefined && !call.done && turnEnded)) {
      return { kind: "closed", word: "did not run" };
    }
    if (exit.reviewing && judged === undefined && !call.done && !turnEnded) {
      return { kind: "reviewing" };
    }
  }
  if (!call.done && !turnEnded) {
    if (approval?.status === "pending") {
      return { kind: "waiting", left };
    }
    const time = elapsed(approval?.closedAt ?? call.startedAt, now);
    if (approval?.status === "allowed" && call.bytes === 0 && time === undefined) {
      return { kind: "allowed" };
    }
    return { kind: "running", elapsed: time };
  }
  // NOTE: after an approval the time counts from the answer, as the loader did.
  const time = between(approval?.closedAt ?? call.startedAt, call.endedAt);
  const parts: string[] = [];
  if (call.exitCode !== undefined) {
    parts.push(String(call.exitCode));
  }
  if (!call.done) {
    // The turn ended first, such as at an interrupt: the call never answered.
    return { kind: "failed", detail: parts.length === 0 ? "stopped" : parts.join(" · ") };
  }
  if (call.refusal !== undefined) {
    return { kind: "failed", detail: "refused" };
  }
  if (call.tool === "read_file" && !call.isError && call.output !== undefined) {
    const attached = call.attachments?.[0]?.kind;
    return {
      kind: "done",
      detail:
        attached?.kind === "image"
          ? `image ${attached.width}x${attached.height}`
          : lineCount(call.output),
    };
  }
  if (time !== undefined) {
    parts.push(time);
  }
  const detail = parts.length === 0 ? (call.isError ? "failed" : "done") : parts.join(" · ");
  return call.isError ? { kind: "failed", detail } : { kind: "done", detail };
}

/** The header of a step of web search: `web` and the query, or `web` and `open <page>`. */
function webHeader(web: WebStepView): ToolHeader {
  if (web.action === "open") {
    return {
      verb: "web",
      subject: web.url === undefined ? "open" : `open ${webPage(web.url)}`,
      wraps: false,
    };
  }
  if (web.action === "search") {
    // A blank query names nothing, so the block says `web search` as for none.
    const query = web.query?.trim() === "" ? undefined : web.query;
    return { verb: "web", subject: query ?? "search", wraps: false };
  }
  return { verb: "web", subject: "", wraps: false };
}

/** The status of a step of web search: its count of results and its time, or why it failed. */
function webStatus(
  call: ToolCallView,
  web: WebStepView,
  turnEnded: boolean,
  now: number,
): ToolStatus {
  if (!call.done && !turnEnded) {
    return { kind: "running", elapsed: elapsed(call.startedAt, now) };
  }
  const time = between(call.startedAt, call.endedAt);
  if (!call.done) {
    return { kind: "failed", detail: webReason(web.action, "not_finished") };
  }
  if (web.error !== undefined) {
    const reason = webReason(web.action, web.error);
    return { kind: "failed", detail: time === undefined ? reason : `${reason} · ${time}` };
  }
  const parts: string[] = [];
  if (web.action === "search" && web.results !== undefined) {
    parts.push(web.results === 1 ? "1 result" : `${String(web.results)} results`);
  }
  if (time !== undefined) {
    parts.push(time);
  }
  return { kind: "done", detail: parts.length === 0 ? "done" : parts.join(" · ") };
}

/** Why a step of web search failed, in the words of efr's terminal. */
export function webReason(action: WebAction, error: WebError): string {
  const open = action === "open";
  switch (error) {
    case "too_many_requests":
      return "too many requests";
    case "limit_reached":
      return open ? "page limit of this turn reached" : "search limit of this turn reached";
    case "unavailable":
      return open ? "page not available" : "web search not available";
    case "invalid":
      return open ? "address not accepted" : "query not accepted";
    case "not_allowed":
      return "page not allowed";
    case "not_accessible":
      return "page not reachable";
    case "unsupported":
      return "page type not supported";
    case "not_finished":
      return "did not finish";
    default:
      return "failed";
  }
}

/** The page of `url` as a row names it: without the scheme and `www.`, `protondb.com/app/1`. */
export function webPage(url: string): string {
  const rest = url
    .trim()
    .replace(/^https?:\/\//i, "")
    .replace(/^www\./, "");
  const slash = rest.indexOf("/");
  return slash >= 0 && slash === rest.length - 1 ? rest.slice(0, slash) : rest;
}

/** `61 lines`, `1 line`. */
export function lineCount(text: string): string {
  const count = splitLines(text).length;
  return count === 1 ? "1 line" : `${String(count)} lines`;
}

/** A part of an output line: plain text, or an "error" word. */
export interface OutputSpan {
  /** Where the span begins in its line: its key in a view. */
  readonly start: number;
  readonly text: string;
  readonly error: boolean;
}

/** One line of output. */
export interface OutputLine {
  /** Stable while the output grows: the line's byte offset in the whole output. */
  readonly key: string;
  readonly text: string;
  readonly spans: readonly OutputSpan[];
}

/** The output lines that a block shows. */
export interface ToolOutput {
  readonly lines: readonly OutputLine[];
  /** How many lines the whole output has, as far as the app knows it. */
  readonly total: number;
  /** True when the expanded output is longer than MAX_OUTPUT_LINES. */
  readonly capped: boolean;
}

/** The output of `call` to show: the last 3 lines, or the whole output when `expanded`. */
export function toolOutput(call: ToolCallView, expanded: boolean): ToolOutput {
  if (call.tool === "read_file") {
    // A read shows its size in lines and no output (design 3.7).
    return { lines: [], total: 0, capped: false };
  }
  const notes: string[] = [];
  if (call.refusal !== undefined) {
    notes.push(call.refusal);
  }
  if (call.leftRunning) {
    notes.push("still runs in the shell");
  }
  // The whole output when efrd gave it; else the tail, the end of what came so far.
  const whole = call.done && call.output !== undefined && call.output.length > 0;
  const source = whole ? (call.output ?? "") : call.tail;
  const all = splitLines(source);
  const total = all.length + notes.length;
  const limit = expanded ? MAX_OUTPUT_LINES : TAIL_LINES;
  const from = Math.max(0, all.length - limit);
  // The byte offset of the source in the whole output: the tail is its end.
  const base = whole ? 0 : Math.max(0, call.bytes - utf8Length(source));
  const lines: OutputLine[] = [];
  let offset = utf8Length(all.slice(0, from).join("\n")) + (from > 0 ? 1 : 0);
  for (let i = from; i < all.length; i++) {
    const text = all[i] ?? "";
    lines.push({ key: `o${String(base + offset)}`, text, spans: errorSpans(text) });
    offset += utf8Length(text) + 1;
  }
  for (const note of notes) {
    lines.push({ key: `n${note}`, text: note, spans: [{ start: 0, text: note, error: false }] });
  }
  return { lines, total, capped: expanded && all.length > MAX_OUTPUT_LINES };
}

/** The label of the button under a block: `show all 14 lines`, or undefined when all show. */
export function moreLabel(output: ToolOutput, expanded: boolean): string | undefined {
  if (expanded) {
    return output.total > TAIL_LINES ? "collapse" : undefined;
  }
  return output.total > TAIL_LINES ? `show all ${String(output.total)} lines` : undefined;
}

/** `text` as plain spans and "error" words. */
export function errorSpans(text: string): OutputSpan[] {
  const spans: OutputSpan[] = [];
  const word = /\berror\b/gi;
  let at = 0;
  for (const match of text.matchAll(word)) {
    const start = match.index;
    if (start > at) {
      spans.push({ start: at, text: text.slice(at, start), error: false });
    }
    spans.push({ start, text: match[0], error: true });
    at = start + match[0].length;
  }
  if (at < text.length || spans.length === 0) {
    spans.push({ start: at, text: text.slice(at), error: false });
  }
  return spans;
}

/** The lines of `text`, without a final empty line; none for an empty text. */
function splitLines(text: string): string[] {
  if (text.length === 0) {
    return [];
  }
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  if (lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines;
}

/** The header of a tool input that the model still writes: `writing patch` and its size. */
export interface WritingBlock {
  readonly verb: string;
  readonly size: string;
}

/** The writing block of `input` (design 3.7: only the size grows). */
export function writingBlock(input: ToolInputView): WritingBlock {
  const verb = input.tool === "apply_patch" ? "writing patch" : `writing ${input.tool}`;
  return { verb, size: byteSize(input.bytes) };
}

/**
 * Who answered an approval and when, for VoiceOver (S-Approvals): ` on a phone at 14:32`,
 * ` in a terminal at 14:33`, or only the time.
 */
export function answeredWords(approval: ToolApproval | undefined): string {
  let where = "";
  switch (approval?.answeredBy) {
    case "phone":
      where = " on a phone";
      break;
    case "shell":
    case "cli":
    case "proxy":
      where = " in a terminal";
      break;
    default:
      break;
  }
  const at = approval?.closedAt === undefined ? "" : ` at ${clockTime(approval.closedAt)}`;
  return `${where}${at}`;
}

/** The time left for VoiceOver: `, 42s left`, `, time is up`, or nothing. */
function leftWords(left: string | undefined): string {
  if (left === undefined) {
    return "";
  }
  return /^\d+s$/.test(left) ? `, ${left} left` : `, ${left}`;
}

/** The VoiceOver label of a tool block: what ran and how it ended. */
const QUARANTINE_LABELS: Readonly<Record<QuarantineWord, string>> = {
  kept: "kept",
  "left in quarantine": "left in quarantine",
  "not answered · left in quarantine": "left in quarantine, not answered",
};

export function toolLabel(header: ToolHeader, status: ToolStatus, approval?: ToolApproval): string {
  const what =
    header.verb === "$" ? `Command ${header.subject}` : `${header.verb} ${header.subject}`;
  switch (status.kind) {
    case "waiting":
      return `${what.trim()}, waiting for approval${leftWords(status.left)}`;
    case "allowed":
      return `${what.trim()}, allowed${answeredWords(approval)}`;
    case "reviewing":
      return `${what.trim()}, the reviewer judges it`;
    case "settings":
      return `${what.trim()}, ${status.about.status}, waiting for you`;
    case "quarantined":
      return `${what.trim()}, ${status.about.subject} ${QUARANTINE_LABELS[status.word]}`;
    case "closed":
      switch (status.word) {
        case "denied":
          return `${what.trim()}, denied${answeredWords(approval)}`;
        case "expired":
          return `${what.trim()}, expired, not answered`;
        default:
          return `${what.trim()}, ${status.word}`;
      }
    case "running":
      return `${what.trim()}, running${status.elapsed === undefined ? "" : `, ${status.elapsed}`}`;
    case "done":
      return `${what.trim()}, done, ${status.detail}`;
    default:
      return `${what.trim()}, failed, ${status.detail}`;
  }
}
