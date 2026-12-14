# The clipboard fixtures of `efr clip`

Each `.bin` file is one exchange of `efr clip` with Ghostty for a paste (OSC 5522, ADR
0027). A NUL byte splits it into fields. The protocol bytes never hold a NUL.

1. The paste event that Ghostty sends. The plugin gives it to `efr clip` in
   `EFR_CLIP_EVENT`.
2. The exact read that `efr clip` sends for that event.
3. The reply of Ghostty, as pieces. The first piece comes at once. After it, the
   fields come in pairs: a gap in milliseconds, then the next piece.

The replay of `tests/it/binary.rs` plays a file on a pseudo-terminal. The check of
`crates/efr-screen-ghostty/tests/it/clipboard.rs` makes the same event and reply with
libghostty-vt at the pin, for the read of field 2, and compares them with fields 1 and
3. The password of each event is the fixed word `Zml4dHVyZS1wdw==` (`fixture-pw`).

The clipboard of the fixtures is `image.png` (64 x 48 pixels, a pattern that a script
made, no screenshot) and `text.txt`. An image goes in DATA packets of 4096 bytes.

| File | The case |
|---|---|
| `image.bin` | A paste of an image: Ghostty serves it. |
| `text.bin` | A paste of text. |
| `denied.bin` | `clipboard-read = deny`: Ghostty sends `EPERM` at once. |
| `dialog_allow.bin` | Ghostty shows its dialog, and the user clicks Allow after 4 s. |
| `dialog_deny.bin` | Ghostty shows its dialog, and the user clicks Deny after 4 s. |
| `image_no_data.bin` | The event lists an image, and Ghostty serves no data for it. |

libghostty-vt has no dialog. So the check compares the bytes of the dialog cases with
the reply of libghostty-vt to a granted or a denied read, and not their gaps.
