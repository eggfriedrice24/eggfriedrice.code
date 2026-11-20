// Helpers for the tests of the frozen decoders of released apps: the SHA-256 of the frozen
// files, and the first problem of a schema with a value. Only test files import this
// module.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import type { z } from "zod";

/** The SHA-256 of each file of `names` in `dir`, by name. */
export function frozenSha256(dir: string, names: readonly string[]): Record<string, string> {
  return Object.fromEntries(
    names.map((name) => [
      name,
      createHash("sha256")
        .update(readFileSync(join(dir, name)))
        .digest("hex"),
    ]),
  );
}

/** The first problem of `schema` with `value`, or undefined when it passes. */
export function problem(schema: z.ZodType, value: unknown): string | undefined {
  const result = schema.safeParse(value);
  return result.success ? undefined : JSON.stringify(result.error.issues[0]);
}
