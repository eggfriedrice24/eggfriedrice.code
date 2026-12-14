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

The bytes come from a capture on Ghostty 1.4.0 (Linux, GTK) with `clipboard-read` not
set. The capture kept every byte that Ghostty sent and the time of each read of the
terminal. Each piece of a reply is one read of the capture. The gaps between the reads
of one reply were under 1 ms, so they are 0. The capture put a fixed word in place of
each password, and the fixtures put `Zml4dHVyZS1wdw==` there.

The clipboard of the fixtures is `image.png` (64 x 64 pixels, a pattern that the
capture script made, no screenshot) and `text.txt` (a line that the capture script
made). Ghostty sends an image in DATA packets of 4096 bytes.

| File | The case | Source |
|---|---|---|
| `image.bin` | A paste of an image: Ghostty serves it. | The capture. |
| `text.bin` | A paste of text. The event lists the 5 types of a text on the clipboard. | The capture. |
| `dialog_allow.bin` | Ghostty shows its dialog, and the user clicks Allow. | The capture. The click came after 7.5 s. The fixture puts it at 4 s, after the 3 s that `efr clip` waits for the first byte. |
| `dialog_deny.bin` | Ghostty shows its dialog, and the user clicks Deny after 1.5 s. | The capture. |
| `denied.bin` | `clipboard-read = deny`: Ghostty sends `EPERM` at once. | The packet of the capture. The time comes from the source of Ghostty, because the capture did not run this policy. |
| `image_no_data.bin` | The event lists an image, and Ghostty serves no data for it. | The encoder rules of Ghostty, because no capture has this case. |

In the capture, only a read with no password got the dialog: the read of a paste,
with its password, got no dialog. So the dialog fixtures put the event and the read of
`efr clip` in front of the reply of the capture.

libghostty-vt has no dialog. So the check compares the bytes of the dialog cases with
the reply of libghostty-vt to a granted or a denied read, and not their gaps.
