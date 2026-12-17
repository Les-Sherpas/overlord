# One place to answer an ask

An ask (a session's `ask` form, or a `card` with buttons) is answered in its row of the page head's Questions list, and nowhere else.

- A card is drawn as the chat draws one: its title, its body in the sandboxed, themed frame, then its buttons, a note and Decline.
- A plain choice of two or three short options shows its one-tap buttons.
- Any other form is drawn in place, with Send and Decline.
- The "Answer …" dialog is gone. It opened over the main chat and dropped the card's title.
- Every other place that names an ask only says **Open** and opens the list at that ask, its row scrolled to and focused: the pop-up, the notification centre, the home's Needs you strip, the Tasks page's Asks section, a task's "Asks you" chip and its menu. None of them has an Answer button of its own.

Rendered from the invented fixtures of `QuestionsButton.stories.tsx` at 1440×900 and 390×844.

## A card with buttons

| | Desktop | Phone |
|---|---|---|
| Before: the list | ![](ask-answer-one-path/before-card-desktop.png) | ![](ask-answer-one-path/before-card-phone.png) |
| Before: "Note…" opened the dialog | ![](ask-answer-one-path/before-card-dialog-desktop.png) | ![](ask-answer-one-path/before-card-dialog-phone.png) |
| After: answered in the row | ![](ask-answer-one-path/after-card-desktop.png) | ![](ask-answer-one-path/after-card-phone.png) |

## A form

| | Desktop | Phone |
|---|---|---|
| Before: the list | ![](ask-answer-one-path/before-form-desktop.png) | ![](ask-answer-one-path/before-form-phone.png) |
| Before: Answer opened the dialog | ![](ask-answer-one-path/before-form-dialog-desktop.png) | ![](ask-answer-one-path/before-form-dialog-phone.png) |
| After: answered in the row | ![](ask-answer-one-path/after-form-desktop.png) | ![](ask-answer-one-path/after-form-phone.png) |
