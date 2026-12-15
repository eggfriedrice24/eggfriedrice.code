# 0032: One renderer for the rows above a prompt

Status: accepted, 2026-12-14 (0.0.17).

## Context

When nobody follows a conversation, efrd tells its terminal with a line in
`<runtime>/notices/<tty>`. The zsh plugin prints the line above the waiting prompt
and starts no program for it. Up to 0.0.16, each line was text that efrd built: the
end of a background job, a held job notice, a port that efr forwards, and the end of
a turn that job notices started (a wake turn). The end of a wake turn put the start
of the answer into one muted line.

These lines did not look like the rows of a turn. A job row had other words than the
same row in a followed turn and in `efr history`. The answer of a wake turn lost its
Markdown and its work, and a person read a cut text with no way to see the rest at
that place. efrd cannot render the rows itself: it does not know the width, the
colours, the glyphs or the font of the terminal, and it must not write to a terminal.
The plugin cannot render them either: it is zsh, and the renderer of efr is Rust.

A shell loads the plugin once. After an update, each open terminal runs the old
plugin with the new efrd until the user starts a new shell. So a new form of a notice
line must also print correctly in a plugin of 0.0.16.

## Decision

1. **One renderer.** The rows of a job and of a wake turn above a waiting prompt come
   from the same code as the rows of a followed turn and of `efr history`. efrd marks
   the notice line of each job row (its end, a batch of lines of a watch that matched,
   a notice that waits, a port that efr forwards) and of the end of a wake turn. The
   range of a wake turn starts at its first `job_notice`, so the rows of the jobs that
   started it stand on lines of their own before it. `efr jobs stop` shows the rows of
   the end that it waited for, so its terminal gets no line of that end; efrd holds
   the notices of the conversation for that terminal until the stop answers. A view
   that stops a job (Ctrl+X) shows the end from its subscription. The plugin collects
   the marked lines that follow one another and runs the hidden command `efr notice`
   once for them, with each mark as an argument. `efr notice` reads the events of each
   mark with `conversation.history` and writes their rows: a job row, or the head row
   of the wake turn, its work, its answer cut to the room of a held text
   (`… 5 more rows · ,last shows all`) and its end rows.
2. **Stdout is the terminal.** The plugin runs `efr notice` with stdin from
   `/dev/null` and stdout on the terminal, and does not capture the output. So `efr`
   learns the width, the rows, the colour depth, `NO_COLOR` and the glyphs as every
   other command does, with no flag and no variable. When its stdout is no terminal,
   it writes nothing and exits 1.
3. **One write or none.** `efr notice` builds all rows in memory and writes them in
   one write. On any fault (a mark that it cannot read, a failed read, a range that
   the reads do not reach, the deadline) it writes nothing and exits 1. So a prompt
   never shows half of the rows. The plugin reads only the exit code.
4. **A deadline of 1 s.** The waiting prompt waits for `efr notice`, so the command
   has 1 s from the connection to the last row. It reads at most 3 pages of events
   for each mark, and the first read asks for the range and 20 more events. The head
   row of a turn also reads its title with `conversations.recent`.
5. **The plain text stays.** Each marked line also holds its plain text, in the
   pieces of the old form (`<role>` and a tab and `<text>`). When `efr notice` fails,
   the plugin prints these pieces, as before. The plain text of a job row is the
   words of the protocol (`job j3 ended after 4m 12s · npm run build`), and the plain
   text of a wake turn names its jobs and `,last`
   (`efr: job notice turn finished (job j1): <title>; ,last shows it`).
6. **A mark that an old plugin prints as nothing.** The mark is the first pair of the
   line: the role word `view:<conversation id>:<first>-<last>` with an empty text. A
   plugin of 0.0.16 paints a piece of an unknown role as its text, so it prints
   nothing for the mark and then the plain text. The plugin of 0.0.17 takes a mark
   only when the role matches that form and the text is empty, so no other text of
   the file becomes an argument of `efr`.
7. **What stays with no program.** The plugin starts `efr` only for a marked line.
   The lines of a question, of the end of a turn that you sent, of the hidden shell,
   and every line of an old efrd stay plain text, and the plugin prints them in their
   place with no program, as before.

## Consequences

- A job row and a wake turn read the same in a followed turn, above a waiting prompt
  and in `efr history`. A change of their words or of their look changes one place.
- At a wake, and at the next prompt for the lines that came while a program ran, the
  plugin starts one short program. It reads the events over the local socket and
  writes once. A failure costs at most 1 s before the prompt and then shows the old
  plain text.
- A turn whose answer is long shows only the room of a held text. `,last` shows the
  rest.
- The notice file holds no text of the answer. `efr notice` reads the answer from
  efrd.
- A plugin of 0.0.16 in an open shell shows the plain text until the user starts a
  new shell. A plugin test with the frozen print function of 0.0.16 holds this.
