# 0029: In auto, a call gets only what the model declares

Status: accepted, 2026-11-20. It amends ADR 0006 (the prediction of exits), 0010
(jobs), 0011 (the views), 0013 (the bus filter), 0015 (full mode as `auto`) and 0023
(the reviewer). ADR 0024 (logins as grants) does not change. Amended by ADR 0031
(0.0.17): decision 10 changes. Full mode has no questions, no policy rows and no
floors; the delete guard refuses only a delete of the whole tree of `/`, `~` or a dir
above `~`. Decision 8 holds with one change: a refusal of the guard counts toward the
3 refusals in a row that stop a turn.

## Context

Before 0.0.15, `auto` found the needs of a shell call in the text of its line. efr
read the line for writes, hosts, sockets, buses, devices, `sudo`, uploads, deletes
and changes that run later (`exits::predict`), for the views of the host
(`exits::views`, `mount_view_line`), and for the facts that efrd collected for the
reviewer (`exits::fact_requests`). Tables of programs below `exits/` gave each program
its kind.

A script hides its programs from all of these reads. In a real run, the model started
a network monitor as a background job: `bash $SCRATCH/netmon.sh`. The line showed no
network program, so the job got no network. Each `ping` of the script failed, the
script wrote "DISCONNECTED" for every minute, and the model reported a broken network
to the user for an hour. No part of efr told the model that the sandbox refused the
sends. Other cases of the same run had the same cause: a docker loop, a `df` in a
script, a log write to a path that the line did not show.

The guessing also made errors in the other direction. A word in arithmetic, such as
`(( p > 90 ))`, read as a write of the file `90`. Each such fix (0.0.14) made the
parser larger, and each review of the parser found one more form.

Two more facts:

- The sandbox holds every call that stays inside it, also a script. Only what leaves
  the sandbox needs a decision.
- With a guess, a part of the line could also run outside the sandbox with no word
  of the model: a write of a new file in the home directory, a floor file, a synced
  folder and the docker socket ran the whole line in the exit child.

## Decision

1. In `auto`, efr gives a shell call nothing beyond the sandbox, except for a need
   that the model declared for that call (`needs`). No read of a line, a script or an
   output gives or removes a grant. A read of a line can refuse a call or make its
   route stricter.
2. A need that efr cannot use, or cannot serve in the sandbox, is an error. efr never
   drops one in silence and never runs the line outside the sandbox for it. The error
   tells the model what to change.
3. The reviewer judges each need. The call runs only when all pass. It stays in the
   sandbox with exactly those grants. Only `needs.outside` leaves the sandbox: one
   command, the strict route, never a job. (Amends 0023, decision 2.) A login never
   goes to a job either, with one exception that the user chose on 2026-11-20: the
   unmask of a `.env` file in the turn's project or a registered project, such as for
   a dev server, on the strict route of a login and with one command in the line.
4. The whole network (`open_network`) and a container or service socket take the
   strict route. Such a socket gives root also in the sandbox, so the reviewer judges
   it as it judges `outside`.
5. A view is declared with `needs.view` and gets no review. (Amends 0011 and 0013.)
6. efr tells the model about a refusal only from facts: the proxy's log, the bus
   filter's log, the kernel's no-route counter, the flag of efr's own `df` function
   and the exit code. efr never reads the output for a refusal.
7. A job start answers after at most 2 seconds with the facts so far. A job gets at
   most one notice of its own for a refused network use. efr does not stop the job.
   (Amends 0010.)
8. `auto` does not review a delete inside the write roots. The snapshot and
   `efr undo` are the floor. With `undo.enabled = false` there is no floor, and efr
   warns. The delete guard of full mode reads each shell line of `auto` and refuses
   the large trees with no review. (0023, decision 4, now on the guard.)
9. A label from the one command of an `outside` or login line (`privilege`, a
   publish) can make a route stricter. It never gives a grant. The publish guard is
   keyed on the login grant. (Amends 0023, decision 3.)
10. Full mode keeps its questions with policy rows, write exits from the declared
    paths and the delete guard. It no longer decides as `auto`. (Amends 0015.)
11. The named route and the undo of unit links, crontab and linger end. Old undo
    entries stay usable for one release.
12. `ExitSource::Predicted` and all exit kinds stay on the wire for stored records.

### The members of `needs`

| Member | What it gives | Route |
|---|---|---|
| `write` | a bind of exactly the path in the sandbox: an existing file alone, an existing directory with all that is in it, a new path made by efrd and bound; never the directory around a file | the reviewer; the strict route in a synced folder |
| `hosts` | one host and port through the proxy; a host name on port 22 or an `ssh://` word is one ssh tunnel to that host and port, which efr's `ProxyCommand` in the call's ssh config uses; another port other than 443 and 80, an IP address or `localhost` opens the whole network | the reviewer; the strict route for an ssh tunnel and for the whole network |
| `network` (new) | the machine's network namespace, with no proxy (kind `host`, grant `open_network`) | the strict route |
| `view` (new) | `network`, `mounts`, `system_bus`, `session_bus`: read-only views; the network view goes only with `write` and `unmask`, and beside `network`, which holds it, efr drops it with a note | no review |
| `sockets` | one socket; a container or service socket is kind `privilege` | the reviewer; the strict route for a login or a container socket |
| `bus` | the whole system or session bus | the reviewer; the session bus only by name |
| `desktop` (new) | the control socket of each named desktop | the strict route |
| `device`, `unmask`, `env`, `keyring` | as before (ADR 0024); a masked project `.env` reads as one comment line of efr in place of an empty file; an unmask opens exactly the hidden path that it names, so an unmask of a folder above a hidden path, such as `~/.config/gh`, is an error that names the hidden paths | as before; a job holds only the unmask of a project `.env` |
| `outside` | a run outside the sandbox, alone in the call | the strict route |

The strict route is `Approver::User`: the reviewer's allow stands only when it also
finds that a user message authorizes the action.

### What `needs.write` cannot open

A floor file (it runs code later), a mask, a path at or above a write root and a path
outside the home directory are errors. The error names `write_file` and `edit` for a
file, and `needs.outside` for the one command. `sandbox.write_roots` stays the user's
standing answer for a directory outside home.

## Consequences

- A call that needs more than the floor fails first when the model does not declare
  the need. The research estimate is about 3 % of commands and 1 prompt in 8, and
  10.6 % of commands in system work. The release measures the real rate with a real
  model before the merge (step 9 of the plan).
- Some cases stay silent, because no fact shows them: a read of a mask (`cat` of a
  token file prints nothing and exits 0), `ss` and `ip` with no view, the `df` of a
  script, and a tool that fails at `socket()` before any route lookup. The tool text
  names each. A masked project `.env` is no longer silent: its mask holds one comment
  line of efr, because a listing that showed an empty file led the model to a false
  "the file is empty" (r015 step 9).
- An outside or login line may name `$SCRATCH`, efr's own value in every call; every
  other variable stays refused by the one-command rule.
- A delete inside the write roots that undo cannot bring back has no review now:
  `shred`, `git clean -x`, `git gc --prune`, files over the snapshot limits, the
  deletes of a job, a delete of the whole turn's project, and every delete when
  `undo.enabled = false`.
- Known limits. A publish or a push with a token written in the line runs with no
  review, under the upload budget of the proxy (4 MiB). The sandbox holds no login, so
  such a token came from the user or from a reviewed call. A job that polls a refused
  host with no watch learns of it only at its end. A line with the docker socket can
  hold more than one command, and that socket gives root: the reviewer judges it as
  `outside`, and it never runs as a job.
- The prediction, its tables of programs, the views by line, the facts of a line and
  the named route of units, cron and linger go. The release diff of the Rust code is
  about +4,100 and -5,750 lines, and of the tests about +5,100 and -6,450 lines.
- The reviewer gets one verdict for each need. The record lists the needs with ids
  (`n1`, `n2`), and the answer names the ids that it refuses. The model reads which
  need was refused and can ask again with a narrower need. A denial counts in the row
  of 3 only when the call repeats a refused need, or when the denial names no need.

## Alternatives

1. **Keep the guessing and fix the parser.** Rejected: each fix found one more form,
   and a script hides its programs from every parser.
2. **Keep the exit child for the kinds that need no new path** (a floor file, a mask,
   a synced folder, the docker socket), with the strict route. Rejected: it keeps a
   hidden run outside the sandbox, which is the class of surprise that started this
   work.
3. **Keep the three text triggers of the views.** Rejected: the rule then has an
   exception, and a script still gets no mount view. The `df` flag shows the case that
   matters.
4. **Keep the prediction for full mode for one more release.** Rejected: the guessing
   code would stay alive and need its parser fixes. Full mode keeps its questions with
   a fixed list of policy rows.
5. **A label for a publish or a push by its verb alone.** Rejected: it reads every
   line for a table of verbs, a script hides the verb, and that is the guessing that
   this decision removes.
