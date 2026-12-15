// The quarantine question with the reviewer off (Q-Quarantine 1 to 6): the reducer keeps
// it on the tool call, and the strip, the sheet and the card say it in efr's words.

import { describe, expect, it } from "vitest";

import type { SurfaceChange } from "@/lib/protocol/generated";
import type { Event, EventOf, SubscribeItem } from "@/lib/protocol/wire";
import { findQuarantine, pendingWaits, type StreamState } from "@/lib/stream/reducer";
import {
  eventItem,
  run,
  toolCallCompleted,
  toolCallStarted,
  turnCompleted,
  turnStarted,
} from "@/lib/stream/testing";
import {
  quarantineAbout,
  quarantineAnswer,
  quarantineLine,
  quarantineSheet,
  quarantineStrip,
} from "./quarantine";
import { selectComposerStatus, statusParts } from "./composer-state";
import { toolLabel, toolStatus, toolHeader } from "./tool-block";

const QUESTION = "019a9b1c-3d00-7a10-8b20-0000000000a1";
const CWD = "/home/me";

const FSMONITOR: SurfaceChange = {
  path: "/home/me/.git/config",
  rule: "config_code_key",
  key: "core.fsmonitor",
  quarantined: true,
};
const HOOK: SurfaceChange = {
  path: "/home/me/.git/hooks/pre-commit",
  rule: "hook_planted",
  quarantined: true,
};
const ENVRC: SurfaceChange = {
  path: "/home/me/.envrc",
  rule: "protected_name_created",
  quarantined: false,
};

// AP-Floor: a project under the home directory, and the protected paths of the home.
const CWD_REPO = "/home/me/p/app";
const FSMONITOR_REPO: SurfaceChange = { ...FSMONITOR, path: `${CWD_REPO}/.git/config` };
const AUTOSTART: SurfaceChange = {
  path: "/home/me/.config/autostart",
  rule: "floor_created",
  quarantined: true,
  does: "autostart",
  dir: true,
};
const BIN: SurfaceChange = {
  path: "/home/me/.local/bin",
  rule: "floor_created",
  quarantined: true,
  does: "path_dir",
  dir: true,
};
const ZSHRC: SurfaceChange = {
  path: "/home/me/.zshrc",
  rule: "floor_created",
  quarantined: true,
  does: "shell_startup",
};

/** What a question about git settings is, in the words of each place. */
const GIT = quarantineAbout([FSMONITOR]);

let seq = 0;
const event = (body: Event): SubscribeItem => eventItem(++seq, body);

function asked(changes: readonly SurfaceChange[]): EventOf<"surface_question_requested"> {
  return {
    kind: "surface_question_requested",
    turn_id: "t1",
    call_id: "c1",
    question_id: QUESTION,
    changes: [...changes],
  };
}

function answered(
  keep: boolean,
  origin?: EventOf<"surface_question_answered">["origin"],
): EventOf<"surface_question_answered"> {
  const body: EventOf<"surface_question_answered"> = {
    kind: "surface_question_answered",
    turn_id: "t1",
    question_id: QUESTION,
    keep,
  };
  if (origin !== undefined) {
    body.origin = origin;
  }
  return body;
}

function stateOf(...bodies: Event[]): StreamState {
  return run([
    event(turnStarted("t1")),
    event(toolCallStarted("t1", "c1", "shell", { command: "pre-commit install" })),
    event(toolCallCompleted("t1", "c1", "installed")),
    ...bodies.map(event),
  ]);
}

function questionOf(state: StreamState) {
  const question = findQuarantine(state, "c1");
  if (question === undefined) {
    throw new Error("no question");
  }
  return question;
}

describe("the quarantine question", () => {
  it("waits on the card of its call, and the phone can answer it", () => {
    const state = stateOf(asked([FSMONITOR]));
    const question = questionOf(state);
    expect(question.answer).toBe("pending");
    expect(pendingWaits(state).quarantine).toEqual([question]);
    const call = state.turns.get("t1")?.tools.get("c1");
    if (call === undefined) {
      throw new Error("no call");
    }
    expect(toolStatus(call, false, 0)).toEqual({ kind: "settings", about: GIT });
    expect(toolLabel(toolHeader(call), toolStatus(call, false, 0))).toBe(
      "Command pre-commit install, git settings changed, waiting for you",
    );
    // The phone can answer Leave (Q-Quarantine 8), so the question waits for the user here.
    expect(statusParts(selectComposerStatus(state, 0)).at(-1)).toEqual({
      key: "waiting",
      text: "waiting for you",
      tone: "accent_primary",
    });
  });

  it("asks about one change by its path, and about many by their count", () => {
    expect(quarantineLine(questionOf(stateOf(asked([FSMONITOR]))), CWD)).toBe(
      "keep .git/config (core.fsmonitor)?",
    );
    expect(quarantineLine(questionOf(stateOf(asked([FSMONITOR, HOOK]))), CWD)).toBe(
      "keep 2 git changes?",
    );
    expect(quarantineStrip(questionOf(stateOf(asked([FSMONITOR]))), CWD, "desktop")).toEqual({
      callId: "c1",
      questionId: QUESTION,
      line: "keep .git/config (core.fsmonitor)?",
      path: undefined,
      label: "Git settings changed: keep .git/config (core.fsmonitor)?",
      hint: "Opens the changed git settings.",
      keepElsewhere: "Keep on desktop",
      keepLabel: "Keep is possible only on desktop",
      leaveHint: "The git settings stay in quarantine.",
    });
  });

  it("lists only the changes that went to quarantine in the sheet", () => {
    const question = questionOf(stateOf(asked([FSMONITOR, HOOK, ENVRC])));
    expect(quarantineSheet(question, CWD, "desktop", false)).toEqual({
      rows: [
        { path: ".git/config", what: "core.fsmonitor" },
        { path: ".git/hooks/pre-commit", what: "a new hook" },
      ],
      quiet: "Git settings that run programs, moved to quarantine, where nothing reads them.",
      title: "Changed git settings",
      questionId: QUESTION,
      keepElsewhere: "Keep on desktop",
      keepLabel: "Keep is possible only on desktop",
      leaveHint: "The git settings stay in quarantine.",
      closed: undefined,
    });
  });

  it("says how it ended: kept, left, or not answered", () => {
    const left = stateOf(asked([FSMONITOR]), answered(false, "shell"));
    const call = left.turns.get("t1")?.tools.get("c1");
    if (call === undefined) {
      throw new Error("no call");
    }
    expect(toolStatus(call, false, 0)).toEqual({
      kind: "quarantined",
      word: "left in quarantine",
      about: GIT,
    });
    expect(pendingWaits(left).quarantine).toEqual([]);
    expect(quarantineSheet(questionOf(left), CWD, "desktop", false)).toMatchObject({
      keepElsewhere: undefined,
      closed: "left in quarantine · on desktop",
    });
    const kept = stateOf(asked([FSMONITOR]), answered(true, "shell"));
    expect(quarantineAnswer(questionOf(kept), false, "desktop")).toBe("kept · on desktop");
    // No origin: the question expired or the turn was interrupted.
    const expired = stateOf(asked([FSMONITOR]), answered(false));
    expect(questionOf(expired).answer).toBe("not_answered");
    expect(quarantineAnswer(questionOf(expired), false, "desktop")).toBe(
      "not answered · left in quarantine",
    );
    // The first answer wins.
    const twice = stateOf(asked([FSMONITOR]), answered(false, "shell"), answered(true, "cli"));
    expect(questionOf(twice).answer).toBe("left");
  });

  it("closes a question that waits when its turn ends", () => {
    const state = stateOf(asked([FSMONITOR]), turnCompleted("t1"));
    expect(questionOf(state).answer).toBe("not_answered");
    expect(pendingWaits(state).quarantine).toEqual([]);
    const call = state.turns.get("t1")?.tools.get("c1");
    if (call === undefined) {
      throw new Error("no call");
    }
    expect(toolStatus(call, true, 0)).toEqual({
      kind: "quarantined",
      word: "not answered · left in quarantine",
      about: GIT,
    });
  });
});

describe("the quarantine question of a new protected folder (AP-Floor)", () => {
  it("asks about the folder by its kind and count, with its path in the answer row", () => {
    // Frame 3: strip A.
    const question = questionOf(stateOf(asked([AUTOSTART])));
    expect(quarantineStrip(question, CWD_REPO, "desktop")).toEqual({
      callId: "c1",
      questionId: QUESTION,
      line: "keep 1 new protected folder?",
      path: "~/.config/autostart",
      label: "New protected folder: keep 1 new protected folder? ~/.config/autostart",
      hint: "Opens the new protected folder.",
      keepElsewhere: "Keep on desktop",
      keepLabel: "Keep is possible only on desktop",
      leaveHint: "The new folder stays in quarantine.",
    });
  });

  it("lists the folder and what it does in the sheet, with a quiet line of its kind", () => {
    // Frame 5.
    const question = questionOf(stateOf(asked([AUTOSTART])));
    expect(quarantineSheet(question, CWD_REPO, "desktop", false)).toMatchObject({
      rows: [{ path: "~/.config/autostart", what: "a new folder: a program in it runs at login" }],
      quiet:
        "A new folder whose programs run at login, moved to quarantine, where nothing reads it.",
      title: "New protected folder",
      leaveHint: "The new folder stays in quarantine.",
    });
  });

  it("counts each kind when a call changed git settings and made a folder", () => {
    // Frames 6 and 7.
    const question = questionOf(stateOf(asked([FSMONITOR_REPO, AUTOSTART])));
    const strip = quarantineStrip(question, CWD_REPO, "desktop");
    expect(strip).toMatchObject({
      line: "keep 1 git change and 1 new folder?",
      path: undefined,
      label: "2 protected changes: keep 1 git change and 1 new folder?",
    });
    expect(quarantineSheet(question, CWD_REPO, "desktop", false)).toMatchObject({
      rows: [
        { path: ".git/config", what: "core.fsmonitor" },
        { path: "~/.config/autostart", what: "a new folder: a program in it runs at login" },
      ],
      quiet:
        "Git settings and folders that run programs, moved to quarantine, where nothing reads them.",
      title: "2 protected changes",
    });
    expect(
      quarantineLine(questionOf(stateOf(asked([FSMONITOR_REPO, HOOK, AUTOSTART, BIN]))), CWD_REPO),
    ).toBe("keep 2 git changes and 2 new folders?");
  });

  it("counts many folders, and names a file or a path of an older efrd", () => {
    const many = questionOf(stateOf(asked([AUTOSTART, BIN])));
    expect(quarantineLine(many, CWD_REPO)).toBe("keep 2 new protected folders?");
    // The label starts with the kind, so VoiceOver does not say the count twice.
    expect(quarantineStrip(many, CWD_REPO, "desktop")).toMatchObject({
      path: undefined,
      label: "New protected folders: keep 2 new protected folders?",
    });
    expect(quarantineSheet(many, CWD_REPO, "desktop", false).title).toBe("New protected folders");
    expect(quarantineAbout(many.changes)).toMatchObject({
      status: "2 new protected folders",
      quiet: "New protected folders, moved to quarantine, where nothing reads them.",
    });
    // A file of efrd 0.0.17 has a kind and no `dir`.
    const zshrc = questionOf(stateOf(asked([ZSHRC])));
    expect(quarantineLine(zshrc, CWD_REPO)).toBe("keep 1 new protected file?");
    expect(quarantineSheet(zshrc, CWD_REPO, "desktop", false)).toMatchObject({
      rows: [{ path: "~/.zshrc", what: "a new file: your shell runs it at each start" }],
      quiet: "A new protected file, moved to quarantine, where nothing reads it.",
    });
    // An older efrd sends neither member.
    const older = questionOf(stateOf(asked([{ ...AUTOSTART, does: null, dir: false }])));
    expect(quarantineLine(older, CWD_REPO)).toBe("keep 1 new protected path?");
    expect(quarantineSheet(older, CWD_REPO, "desktop", false).rows).toEqual([
      { path: "~/.config/autostart", what: "a new protected path" },
    ]);
    // A folder and a file together are paths.
    expect(quarantineLine(questionOf(stateOf(asked([AUTOSTART, ZSHRC]))), CWD_REPO)).toBe(
      "keep 2 new protected paths?",
    );
  });

  it("waits on the card with the kind, and names it after the answer", () => {
    // Frame 3 (the card) and frame 9.
    const waiting = stateOf(asked([AUTOSTART]));
    const call = waiting.turns.get("t1")?.tools.get("c1");
    if (call === undefined) {
      throw new Error("no call");
    }
    const status = toolStatus(call, false, 0);
    expect(status).toMatchObject({ kind: "settings", about: { status: "new protected folder" } });
    expect(toolLabel(toolHeader(call), status)).toBe(
      "Command pre-commit install, new protected folder, waiting for you",
    );
    const left = stateOf(asked([AUTOSTART]), answered(false));
    const done = left.turns.get("t1")?.tools.get("c1");
    if (done === undefined) {
      throw new Error("no call");
    }
    expect(toolLabel(toolHeader(done), toolStatus(done, false, 0))).toBe(
      "Command pre-commit install, new protected folder left in quarantine, not answered",
    );
    const both = stateOf(asked([FSMONITOR_REPO, AUTOSTART]));
    const card = both.turns.get("t1")?.tools.get("c1");
    if (card === undefined) {
      throw new Error("no call");
    }
    expect(toolStatus(card, false, 0)).toMatchObject({
      about: { status: "2 protected changes", openHint: "Opens the protected changes." },
    });
  });
});
