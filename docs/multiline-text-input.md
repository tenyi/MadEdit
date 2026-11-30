# Fixed-height multiline inputs in auto-height egui windows

The Find and Replace window is an **auto-height egui window** that needs a **fixed-height multiline input** (4 rows, internal scrolling, UltraEdit style). egui makes this hard: `TextEdit::multiline` **grows with its content**, and three rectangles (content, viewport and frame) all affect layout, painting and scrolling. This note records the pitfalls we hit and the structure that works.

**The working structure is a shared widget**; new code should not rebuild it by hand:

- Container and border: `form::scrolling_text_edit` / `form::field_border` (`src/app/form.rs`).
- Key and wheel behavior specific to the Find window: `multiline_field` (`src/app/find.rs`).

## Pitfalls we hit

| Symptom | Cause |
| --- | --- |
| The box grows with pasted or typed content | `TextEdit::multiline` sizes itself to its content and nothing constrained it. |
| The border "bursts" the box when focused (white frame) or scrolled | The border was painted on the TextEdit's **content rect** (its grown full height) instead of the viewport rect. |
| The scroll bar cuts through the box border | `ScrollArea` paints the scroll bar on the viewport edge; when the viewport coincides with the border frame, the bar covers the rounded corners. |
| The red error border covers the title bar while scrolling | The error stroke was anchored to the **content rect**, which moves up as the content scrolls. |
| The status row ("N matches") flickers and the layout jumps | The status row only took space when it had text, so appearing and disappearing pushed the layout by one row. |
| All widgets are drawn on top of each other | `Ui::new_child` **does not advance the parent cursor**. Reserve space with `allocate_exact_size` first, or every following widget is drawn at the origin. |
| The text caret is taller and thicker than the text | egui's `TextEdit` caret is **the row height plus 1.5 points above and below**, and 2 points wide. The row height already includes the font's ascent and descent: at 13 px the row is 15 and the caret 18 px, about a third taller than CJK glyphs. |
| After Ctrl+Enter inserts a newline, the view does not follow and the caret leaves the viewport | The newline was **inserted by hand after the box was drawn**. egui only scrolls the caret into view when it handled the key or changed the text or selection itself; an outside change looks like "no change" on the next frame, so the viewport stays put. |
| Enter in the replace box replaces the next match instead of the current one | Both boxes read the global `key_pressed(Enter)` regardless of focus, and the handler ran Find next before replacing. |

## The fixed structure (now shared)

```rust
// Container + input + border, see src/app/form.rs
let id = ui.scope_id().with("my-field"); // locally unique id (egui 0.37 deprecates Id::new / Ui::id)
let edit = form::scrolling_text_edit(ui, "my-field", id, &mut text, "Hint text", 4, return_key);
form::field_border(ui, &edit, invalid);
let resp = edit.response; // focus, changed() and request_focus() live on this response
// edit.rect is the bordered viewport rect: anchor rect assertions and extra decorations to it
```

`return_key` is the shortcut that inserts a line break (`Option<KeyboardShortcut>`); see the next section.

What the widget does internally (read all of this before changing it):

1. **Pins the container height** to `body row height × rows + vertical padding (4×2) + 16`, with the width taken from `ui.max_rect().width()`.
2. **Paints the background first**: the TextEdit itself has neither frame nor fill.
3. **Reserves space to advance the cursor** with `allocate_exact_size`. `Ui::new_child` does not advance the parent cursor; without the reservation, every following widget overlaps the box.
4. **Puts the `ScrollArea` in a child `Ui` inset by (6, 4)**, with `auto_shrink([false, false])`. `min_scrolled_height` and `max_height` must both be set to the inset height (the viewport height is `max_height` and never follows the content).
5. **Uses a frameless `TextEdit`**: `.id(id).return_key(return_key).frame(Frame::NONE).desired_width(INFINITY)`. Its own frame belongs to the scrolled content and breaks the layout.
6. **Paints the border on the viewport rect** (`form::field_border`): active when focused, hovered when hovered, noninteractive otherwise, and red when `invalid` is true. Never paint it on `resp.rect`, the unclipped content rect that grows with the content and moves when scrolled.
7. **Paints its own caret**: egui has no style setting for caret height. The widget makes `text_cursor.stroke` transparent inside the box and, from the `galley_pos` returned by `TextEdit::show()` and the caret position, draws a line **as tall as the row and 1.5 points wide** (blinking at the style's rate, with its own timer). **Keep egui's caret during an IME composition**: Windows IMEs report an empty active range and egui draws its caret at the active position while composing. egui does not expose the composition state, so track it from `Event::Ime` (a non-empty `Preedit` starts it; an empty `Preedit` or a `Commit` ends it).

The history dropdown arrow and the error border are anchored the same way: to `edit.rect` (the viewport), never to `resp.rect` (the content).

## Enter key behavior (Windows convention)

By default `TextEdit::multiline` inserts `\n` on a **plain Enter**. The Find box needs the opposite: plain Enter runs Find or Replace, and only Ctrl+Enter breaks the line. The solution hands the line break **to the edit itself** (`multiline_field` in `find.rs`):

- Set the `return_key` of `form::scrolling_text_edit` to `Ctrl+Enter` (an `egui::KeyboardShortcut`). When it matches, egui's own event handling inserts `\n`, updates the layout in the same frame, moves the caret and calls `scroll_to_rect` to bring the caret into view.
- **Do not** "add a newline" by changing the text and caret state after the box was drawn. egui only scrolls when it handled the key or changed the text or selection itself (`text_edit/builder.rs`: `response.changed() || selection_changed`). An outside change looks like "no change" on the next frame, so the viewport stays put and the caret moves out of sight.
- Plain Enter and Shift+Enter do not match `return_key` and insert nothing, so the "clone the text, then restore it" workaround is **not needed** (it also copied the text every frame).
- **Only the focused box answers Enter** (`resp.has_focus()`). The Replace tab shows both boxes, and each must handle its own keys: reading the global `key_pressed(Enter)` in both once made Enter in the replace box run Find next before replacing, skipping the current match. Check modifiers the same way as `return_key` (`modifiers.matches_logically(Modifiers::CTRL)`), so the key press that inserts a newline is not a plain Enter.
- If you really need to touch the caret state, use `TextEdit::load_state` → `state.cursor.char_range()`. `CCursor.index` is a **character offset** (`CharIndex(pub usize)`), not a byte offset.
- **Escape goes to an open popup first**: egui's `Popup` handles Escape inside its own `show()` and writes back its open flag, so the flag is already false when checked at the end of the frame. Record whether the popup was open before drawing, and use that to decide whether this Escape belongs to the popup or the window.

## Known tradeoffs

- The mouse wheel moves the caret (in whole rows, `smooth_scroll_delta ÷ row height`) rather than scrolling only the view. egui exempts a focused widget inside a ScrollArea from clipping so the caret stays visible; a view-only scroll would need deep changes inside TextEdit, which is not worth it. In the Find box the caret only sets where the next Find next starts, which is acceptable.
- Pasting a large block can cause a one-frame height flicker (egui's focus clipping exemption applies before the layout settles).
- The AccessKit node of the inner `TextEdit` reports the **unclipped content size**. Automated rect assertions must measure the scroll container (`edit.rect`), not the text node.
- The text size is a fixed 12.5 pt (`SMALL_TEXT` in `find.rs`) and does not scale with the body font size; switching to a relative size requires checking the layout visually again.

## Debugging lessons

- In a `ScrollArea`, the inner response's `resp.rect` is the **content rect** (it grows with the content); the viewport height is `min/max_scrolled_height`. "The box got stretched" always meant a decoration painted on the content rect.
- Measure, do not eyeball: an egui_kittest test that printed widget rects (`query_all_by(...).next().rect()`) found the overlap caused by the unadvanced cursor at once, after two rounds of guessing parameters from screenshots had failed.
- Never edit source files through PowerShell text pipelines (`Get-Content` / `Set-Content`): Windows PowerShell 5.1 decodes UTF-8 as ANSI and silently destroys CJK comments. Edit with an editor tool and recover with `git show HEAD:<path>`.
- When replacing a block of a hundred lines or more, do not copy `old_string` by hand; one character is easily missed. Use a script that reads and writes bytes and **checks anchors**: verify the first and last anchor lines and abort without writing if they do not match. This repository's working tree uses CRLF (`core.autocrlf=true`), so convert LF written by a whole-file `write` back to CRLF.
