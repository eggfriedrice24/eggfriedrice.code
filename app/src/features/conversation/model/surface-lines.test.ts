/// <reference types="vite/client" />
// The quarantine of auto with the reviewer on (Q-Quarantine 7): no question, one quiet
// line per changed file that runs code on the card of its call.

import { describe, expect, it } from "vitest";

import { pathDoesSchema } from "@/lib/protocol/generated-zod";
import { CALL, item, protocolFixture, rawEvent, TURN } from "@/lib/protocol/testing";
import { eventItem, run, toolCallStarted, turnStarted } from "@/lib/stream/testing";
import { PATH_DOES, surfaceLines, surfaceWhat } from "./exit-words";

// The words of `PathDoes::words` in efr-protocol, which the phone copies.
const PROTOCOL_SUMMARY = import.meta.glob<string>(
  "../../../../../crates/efr-protocol/src/sandbox/summary.rs",
  { eager: true, query: "?raw", import: "default" },
);

/** Each kind of a new protected path, in the order of the fixture of efr-protocol. */
const PATH_DOES_KINDS = pathDoesSchema.array().parse(protocolFixture("path_does"));

/** A new hook at `path` that went to quarantine. */
function change(path: string) {
  return { path, rule: "hook_planted", quarantined: true };
}

describe("surfaceLines", () => {
  it("says what moved to quarantine and what stayed, relative to the working directory", () => {
    const changes = [
      {
        path: "/home/me/code/efr/.git/config",
        rule: "config_code_key",
        key: "core.fsmonitor",
        quarantined: true,
      },
      { path: "/home/me/code/efr/.git/hooks/pre-commit", rule: "hook_planted", quarantined: true },
      { path: "/home/me/code/efr/.envrc", rule: "protected_name_created", quarantined: false },
      { path: "/home/me/other/.git/config", rule: "some_new_rule", quarantined: true },
    ];
    expect(surfaceLines(changes, "/home/me/code/efr")).toEqual([
      ".git/config (core.fsmonitor); moved to quarantine",
      ".git/hooks/pre-commit (a new hook); moved to quarantine",
      ".envrc (a new agent or editor config); left in place",
      "~/other/.git/config (some new rule); moved to quarantine",
    ]);
  });

  it("names a change by its code key, else by its rule", () => {
    expect(surfaceWhat({ path: "/x", rule: "commondir_in_main_git_dir", quarantined: true })).toBe(
      "a commondir that points git at another config",
    );
    expect(
      surfaceWhat({ path: "/x", rule: "config_code_key", key: "core.pager", quarantined: true }),
    ).toBe("core.pager");
  });

  it("names a new protected folder with its kind, as AP-Floor frame 8 shows it", () => {
    const autostart = {
      path: "/home/me/.config/autostart",
      rule: "floor_created",
      quarantined: true,
      does: "autostart",
      dir: true,
    } as const;
    expect(surfaceLines([autostart], "/home/me/p/app")).toEqual([
      "~/.config/autostart (a new folder: a program in it runs at login); moved to quarantine",
    ]);
    const kinds = PATH_DOES_KINDS.map((does) => surfaceWhat({ ...autostart, does }));
    expect(kinds).toEqual([
      "a new folder: a program in it runs at login",
      "a new folder: your shell runs it at each start",
      "a new folder: programs in it are on your PATH",
      "a new folder: a tool runs code from it",
      "a new protected folder",
    ]);
    expect(surfaceWhat({ ...autostart, does: "shell_startup", dir: false })).toBe(
      "a new file: your shell runs it at each start",
    );
    // efrd before 0.0.17 sends no kind and no `dir`.
    expect(surfaceWhat({ path: "/x", rule: "floor_created", quarantined: true })).toBe(
      "a new protected path",
    );
  });

  it("has the words of each kind of a new protected path that efr-protocol has", () => {
    const source = Object.values(PROTOCOL_SUMMARY)[0] ?? "";
    const rust = [...source.matchAll(/PathDoes::(\w+) => "([^"]+)",/g)].map(([, name, words]) => [
      (name ?? "").replace(/(?<=.)([A-Z])/g, "_$1").toLowerCase(),
      words,
    ]);
    expect(rust).toHaveLength(PATH_DOES_KINDS.length);
    expect(Object.fromEntries(rust.filter(([name]) => name !== "unknown"))).toEqual(PATH_DOES);
  });

  it("collects the changes of each sandbox_surface_changed on the tool call", () => {
    const state = run([
      eventItem(1, turnStarted("t1")),
      eventItem(2, toolCallStarted("t1", "c1", "shell")),
      eventItem(3, {
        kind: "sandbox_surface_changed",
        turn_id: "t1",
        call_id: "c1",
        changes: [change("/a")],
        quarantined: true,
      }),
      eventItem(4, {
        kind: "sandbox_surface_changed",
        turn_id: "t1",
        call_id: "c1",
        changes: [change("/b")],
        quarantined: true,
      }),
    ]);
    expect(
      state.turns
        .get("t1")
        ?.tools.get("c1")
        ?.surface?.map((one) => one.path),
    ).toEqual(["/a", "/b"]);
  });

  it("reads a new floor from the wire and names it with the words of efr", () => {
    const floor = { path: "/home/me/.config/autostart", rule: "floor_created", quarantined: true };
    const state = run([
      eventItem(1, turnStarted(TURN)),
      eventItem(2, toolCallStarted(TURN, CALL, "shell")),
      item(rawEvent("sandbox_surface_changed", 3, { changes: [floor], asks: false })),
    ]);
    const surface = state.turns.get(TURN)?.tools.get(CALL)?.surface ?? [];
    expect(surface).toEqual([floor]);
    expect(surfaceLines(surface, "/home/me/code/efr")).toEqual([
      "~/.config/autostart (a new protected path); moved to quarantine",
    ]);
  });
});
