// The quarantine question of the phone (Q-Quarantine 1 to 6, AP-Floor): with the reviewer
// off, a call in auto changed git settings that run programs, or made a protected folder
// such as ~/.config/autostart, efr moved them to quarantine and asks whether to keep
// them. Pure, so each state has a test.
//
// - The strip is one row above the status line: the yolk dot and the question, `keep
//   .git/config (core.fsmonitor)?` or `keep 4 git changes?`. A new protected folder says
//   its kind and count, `keep 1 new protected folder?`, so it never reads as a git
//   change, and its path goes first in the answer row (AP-Floor strip A). Both kinds
//   count each kind: `keep 1 git change and 1 new folder?`.
// - The sheet lists only the changes that went to quarantine (a file left in place cannot
//   be kept): the path, and what it does in efr's words. One quiet line follows, which
//   names the kind.
// - The phone can answer Leave only (Q-Quarantine 8, 9): a phone may not take a change
//   out of quarantine (efr-conversation refuses a Keep with `RemoteSurfaceAnswer`). The
//   strip has two rows: the question, then "Keep on <machine>" in mono 11 text_subtle
//   where the Keep button was, and the capsule Leave. The sheet has the same answer row.
//   The status line says "waiting for you".
// - After the answer: "kept", "left in quarantine", or "not answered · left in
//   quarantine" when the question expired or the turn stopped. An answer of the terminal
//   while the sheet shows adds where it came from: "left in quarantine · on desktop".

import type { Origin, SurfaceChange } from "@/lib/protocol/generated";
import type { QuarantineQuestionView } from "@/lib/stream/reducer";
import { FLOOR_CREATED, floorNoun, type FloorNoun, placeOf, surfaceWhat } from "./exit-words";

/** The quiet line of the sheet of git settings. */
export const QUARANTINE_QUIET =
  "Git settings that run programs, moved to quarantine, where nothing reads them.";

/** What a quarantine question is about, in the words of each place that names it. */
export interface QuarantineAbout {
  /** The status of the waiting card: `git settings changed`, `new protected folder`. */
  readonly status: string;
  /** The start of the VoiceOver label of the strip: `Git settings changed`. */
  readonly label: string;
  /** What the VoiceOver label of an answered card names: `git settings`. */
  readonly subject: string;
  /** The VoiceOver label of the sheet: `Changed git settings`, `New protected folder`. */
  readonly title: string;
  /** The VoiceOver hint of the strip and of the waiting card. */
  readonly openHint: string;
  /** The VoiceOver hint of Leave. */
  readonly leaveHint: string;
  /** The quiet line of the sheet. */
  readonly quiet: string;
}

const GIT_SETTINGS: QuarantineAbout = {
  status: "git settings changed",
  label: "Git settings changed",
  subject: "git settings",
  title: "Changed git settings",
  openHint: "Opens the changed git settings.",
  leaveHint: "The git settings stay in quarantine.",
  quiet: QUARANTINE_QUIET,
};

/** The strip of the question that waits first. */
export interface QuarantineStripModel {
  readonly callId: string;
  /** The question that the Leave answers. */
  readonly questionId: string;
  /** `keep .git/config (core.fsmonitor)?` or `keep 1 new protected folder?`. */
  readonly line: string;
  /** The path of the one new protected path, first in the answer row; else none. */
  readonly path: string | undefined;
  /** The VoiceOver label of the strip. */
  readonly label: string;
  /** The VoiceOver hint of the strip. */
  readonly hint: string;
  /** `Keep on desktop`: not a control, the words where the Keep button was. */
  readonly keepElsewhere: string;
  /** The VoiceOver words of `keepElsewhere`. */
  readonly keepLabel: string;
  /** The VoiceOver hint of Leave. */
  readonly leaveHint: string;
}

/** The visible label of the answer of the phone; VoiceOver says `LEAVE_LABEL`. */
export const LEAVE = "Leave";

/** The VoiceOver label of Leave. */
export const LEAVE_LABEL = "Leave in quarantine";

/** One change of the sheet. */
export interface QuarantineRow {
  /** The path, relative to the working directory of the turn when it lies in it. */
  readonly path: string;
  /** What it does, such as `core.fsmonitor` or `a new hook`. */
  readonly what: string;
}

/** The sheet of a question. */
export interface QuarantineSheetModel {
  readonly rows: readonly QuarantineRow[];
  readonly quiet: string;
  /** The VoiceOver label of the sheet. */
  readonly title: string;
  /** The question that the Leave answers. */
  readonly questionId: string;
  /** `Keep on desktop` while the question waits; with it the row offers Leave. */
  readonly keepElsewhere: string | undefined;
  /** The VoiceOver words of `keepElsewhere`. */
  readonly keepLabel: string;
  /** The VoiceOver hint of Leave. */
  readonly leaveHint: string;
  /** How the question ended, such as `left in quarantine · on desktop`; dims the rows. */
  readonly closed: string | undefined;
}

/** The terminals of efr: an answer from one of them names the machine. */
export const TERMINAL_ORIGINS: ReadonlySet<Origin> = new Set(["shell", "cli", "proxy"]);

/** The changes of a question, split by kind. Only those that went to quarantine count. */
interface Kinds {
  readonly kept: readonly SurfaceChange[];
  /** The new protected paths of `kept`. */
  readonly floors: readonly SurfaceChange[];
  /** The noun that names all of `floors`: `path` when they differ. */
  readonly noun: FloorNoun;
}

function kindsOf(changes: readonly SurfaceChange[]): Kinds {
  const kept = changes.filter((change) => change.quarantined);
  const floors = kept.filter((change) => change.rule === FLOOR_CREATED);
  const nouns = new Set(floors.map(floorNoun));
  const [noun] = nouns;
  return { kept, floors, noun: nouns.size === 1 && noun !== undefined ? noun : "path" };
}

/** `1 new folder`, `2 new folders`. */
function counted(count: number, words: string): string {
  return `${String(count)} ${words}${count === 1 ? "" : "s"}`;
}

/**
 * What the changes of a question are about (AP-Floor): git settings, new protected paths,
 * or both.
 */
export function quarantineAbout(changes: readonly SurfaceChange[]): QuarantineAbout {
  return aboutOf(kindsOf(changes));
}

function aboutOf({ kept, floors, noun }: Kinds): QuarantineAbout {
  const first = floors[0];
  if (first === undefined) {
    return GIT_SETTINGS;
  }
  if (floors.length < kept.length) {
    const status = `${String(kept.length)} protected changes`;
    return {
      status,
      label: status,
      subject: "protected changes",
      title: status,
      openHint: "Opens the protected changes.",
      leaveHint: "The changes stay in quarantine.",
      quiet: `Git settings and ${noun}s that run programs, moved to quarantine, where nothing reads them.`,
    };
  }
  if (floors.length > 1) {
    const title = `New protected ${noun}s`;
    return {
      status: counted(floors.length, `new protected ${noun}`),
      label: title,
      subject: `new protected ${noun}s`,
      title,
      openHint: `Opens the new protected ${noun}s.`,
      leaveHint: `The new ${noun}s stay in quarantine.`,
      quiet: `New protected ${noun}s, moved to quarantine, where nothing reads them.`,
    };
  }
  const title = `New protected ${noun}`;
  return {
    status: `new protected ${noun}`,
    label: title,
    subject: `new protected ${noun}`,
    title,
    openHint: `Opens the new protected ${noun}.`,
    leaveHint: `The new ${noun} stays in quarantine.`,
    quiet:
      first.does === "autostart" && noun === "folder"
        ? "A new folder whose programs run at login, moved to quarantine, where nothing reads it."
        : `A new protected ${noun}, moved to quarantine, where nothing reads it.`,
  };
}

function rowsOf(changes: readonly SurfaceChange[], cwd: string | undefined): QuarantineRow[] {
  return changes.map((change) => ({
    path: placeOf(change.path, cwd),
    what: surfaceWhat(change).replace(/\s+/g, " "),
  }));
}

/**
 * The question of the strip. Git settings: one change by its path and what it does,
 * else the count. New protected paths: their kind and count. Both: each kind by its
 * count.
 */
export function quarantineLine(question: QuarantineQuestionView, cwd: string | undefined): string {
  return lineOf(kindsOf(question.changes), cwd);
}

function lineOf({ kept, floors, noun }: Kinds, cwd: string | undefined): string {
  const git = kept.length - floors.length;
  if (floors.length > 0 && git > 0) {
    return `keep ${counted(git, "git change")} and ${counted(floors.length, `new ${noun}`)}?`;
  }
  if (floors.length > 0) {
    return `keep ${counted(floors.length, `new protected ${noun}`)}?`;
  }
  const [row] = rowsOf(kept, cwd);
  if (kept.length === 1 && row !== undefined) {
    return `keep ${row.path} (${row.what})?`;
  }
  return `keep ${counted(kept.length, "git change")}?`;
}

/** The strip of `question`, or `undefined` when it does not wait. */
export function quarantineStrip(
  question: QuarantineQuestionView,
  cwd: string | undefined,
  machine: string,
): QuarantineStripModel | undefined {
  if (question.answer !== "pending") {
    return undefined;
  }
  const kinds = kindsOf(question.changes);
  const about = aboutOf(kinds);
  const line = lineOf(kinds, cwd);
  // Strip A: the path of a lone new protected path goes first in the answer row.
  const [only] = kinds.floors;
  const path = kinds.kept.length === 1 && only !== undefined ? placeOf(only.path, cwd) : undefined;
  return {
    callId: question.callId,
    questionId: question.questionId,
    line,
    path,
    label: `${about.label}: ${line}${path === undefined ? "" : ` ${path}`}`,
    hint: about.openHint,
    keepElsewhere: `Keep on ${machine}`,
    keepLabel: `Keep is possible only on ${machine}`,
    leaveHint: about.leaveHint,
  };
}

/** How `question` ended, in words; `undefined` while it waits. */
export function quarantineAnswer(
  question: QuarantineQuestionView,
  turnEnded: boolean,
  machine: string,
): string | undefined {
  let words: string;
  switch (question.answer) {
    case "kept":
      words = "kept";
      break;
    case "left":
      words = "left in quarantine";
      break;
    case "not_answered":
      return "not answered · left in quarantine";
    default:
      return turnEnded ? "not answered · left in quarantine" : undefined;
  }
  const origin = question.origin;
  return origin !== undefined && TERMINAL_ORIGINS.has(origin) ? `${words} · on ${machine}` : words;
}

/** The sheet of `question`. `turnEnded` is true when its turn has ended. */
export function quarantineSheet(
  question: QuarantineQuestionView,
  cwd: string | undefined,
  machine: string,
  turnEnded: boolean,
): QuarantineSheetModel {
  const closed = quarantineAnswer(question, turnEnded, machine);
  const kinds = kindsOf(question.changes);
  const about = aboutOf(kinds);
  return {
    rows: rowsOf(kinds.kept, cwd),
    quiet: about.quiet,
    title: about.title,
    questionId: question.questionId,
    keepElsewhere: closed === undefined ? `Keep on ${machine}` : undefined,
    keepLabel: `Keep is possible only on ${machine}`,
    leaveHint: about.leaveHint,
    closed,
  };
}
