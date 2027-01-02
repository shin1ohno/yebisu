# The answer deck: every question an agent waits on, one card after another.

answer-deck-title = Questions
answer-deck-open = Questions, { $count } waiting
answer-deck-close = Close
answer-deck-position = { $at } of { $count }
answer-deck-later = Later
answer-deck-next = Next
answer-deck-open-terminal = Open terminal
answer-deck-dismiss = Dismiss
answer-deck-undo = Undo
answer-deck-held = { $choice } → { $project }
answer-deck-sending = { $count } sending
answer-deck-problem-count = { $count ->
    [one] 1 problem
   *[other] { $count } problems
}
answer-deck-keys = 1–9 choose · ⏎ suggested · R reply · ⌘O terminal · U undo · → later
answer-deck-keys-typing = ⌘⏎ send · ⎋ choices
answer-deck-hold-left = Goes back to the terminal in { $count } min

## After the last card

answer-deck-empty = No question is waiting.
answer-deck-empty-read = No question on the hosts that were read.
answer-deck-done = All questions are answered.
answer-deck-done-read = All questions on the hosts that were read are answered.
answer-deck-done-in = { $count ->
    [one] 1 answered in { $time }
   *[other] { $count } answered in { $time }
}
answer-deck-delivered = { $count } delivered
answer-deck-elsewhere = { $count } decided elsewhere
answer-deck-problems = { $count } without effect
answer-deck-new = { $count ->
    [one] 1 new question
   *[other] { $count } new questions
}
answer-deck-show-new = Show
answer-deck-ended-title = Agents that ended their turn; some may have asked something in plain words
answer-deck-never-seen = Codex outside its daemon and programs that report nothing are never seen here.
answer-deck-gaps = { $count } not seen
answer-deck-gaps-title = What the deck cannot see
answer-deck-loading = Reading { $host }…
answer-deck-host-offline = { $host } is not connected: its questions are not here.
answer-deck-host-reconnect = { $host } waits to be connected again: its questions are not here.
answer-deck-host-herdr1 = { $host } shows only Herdr 1: its agents are listed when they wait, without their questions.
answer-deck-host-none = { $host }: no default session is running, so its questions cannot be read.
answer-deck-host-spaces = { $host }: { $count } terminals wait in spaces that are not shown here.
answer-deck-host-unread = { $host }: { $count ->
    [one] 1 space could not be read just now.
   *[other] { $count } spaces could not be read just now.
}
answer-deck-host-unsent = { $host }: { $count ->
    [one] 1 of your answers did not reach it. That question waits there.
   *[other] { $count } of your answers did not reach it. Those questions wait there.
}
answer-deck-host-put-away = { $host }: { $count ->
    [one] 1 answer you put away is not confirmed.
   *[other] { $count } answers you put away are not confirmed.
}
answer-deck-host-untaken = { $host }: { $count } answers of another device are not taken yet.
answer-deck-host-unconfirmed = { $host }: { $count } answers from before the app was started again are not confirmed.
answer-deck-host-failed = { $host } could not be read. It is tried again.
answer-deck-host-unchecked = { $host }: its agents could not be checked just now.
answer-deck-host-helper = { $host }: the helper yebisu-ask is not installed, so agents there have no cards.
answer-deck-host-watch = { $host }: the helper’s watch does not run, so Codex has no cards.
answer-deck-host-silent = { $host }: { $count ->
    [one] 1 agent reports no status, so it is not seen when it waits outside a card.
   *[other] { $count } agents report no status, so they are not seen when they wait outside a card.
}
answer-deck-host-more = { $host }: { $count } more agents were not listed.
answer-deck-host-machine = { $machine }, added to { $host }: only its waiting terminals are seen.
answer-deck-elsewhere-title = Decided without this device
answer-deck-elsewhere-line = { $host }: { $what } · { $choice } · { $from } · { $age }
answer-deck-elsewhere-unknown = a question that was not seen here
answer-deck-elsewhere-terminal = in the terminal
answer-deck-elsewhere-no-choice = decided
answer-deck-elsewhere-more = and { $count } more

## Who asks, and since when

answer-deck-age-seconds = just now
answer-deck-age-minutes = { $count } min ago
answer-deck-age-hours = { $hours } h { $minutes } min ago
answer-deck-age-days = { $count ->
    [one] { $count } day ago
   *[other] { $count } days ago
}
answer-deck-more = more ›
answer-deck-asked-tonight = { $kind } · asked { $count } times tonight
answer-deck-same-command = Same command as the last card
answer-deck-same-command-folder = Same command as the last card, in another folder
answer-deck-same-command-host = Same command as the last card, on another host

## What is asked

answer-deck-project = Project: { $folder }
answer-deck-other-folder = Runs in another folder. The agent was started in { $folder }
answer-deck-command = Command
answer-deck-agent-note = The agent says about it
answer-deck-files = { $count } files
answer-deck-changes = { $path }  +{ $added } −{ $removed }
answer-deck-change-add = New file
answer-deck-change-delete = Deletes the file
answer-deck-change-move = Moves the file
answer-deck-said-may-warn = The terminal’s dialog was not read: it may show a warning that is not here.
answer-deck-said-sandbox = Codex does not say whether this runs outside its sandbox. It may.
answer-deck-said-may-offer = The terminal may offer more choices.
answer-deck-said-goes-on = Closing the terminal does not stop this agent.
answer-deck-outline = Headings
answer-deck-plan = Plan
answer-deck-details = Details
answer-deck-grants = Yes also allows
answer-deck-choice-grants = “{ $choice }” also allows
answer-deck-extra = { $name }
answer-deck-ask = Question { $count }
answer-deck-terminal-text = What the terminal shows
answer-deck-context = What the agent said before
answer-deck-terminal-only = Only in the terminal
answer-deck-truncated = The question was too long and was cut, so it cannot be approved here.
answer-deck-blank = { $count } blank lines
answer-deck-unseen = ↓ { $count } of { $lines } lines not seen
answer-deck-look = Claude points here: { $why }
answer-deck-more-marks = +{ $count } more marked lines
answer-deck-marks = { $count ->
    [one] 1 hidden or look-alike character is written out.
   *[other] { $count } hidden or look-alike characters are written out.
}
answer-deck-unknown = This version cannot show: { $fields }
answer-deck-found-destroys = Deletes
answer-deck-found-publishes = Publishes
answer-deck-found-forces = Forces
answer-deck-found-interprets = Runs text as a program
answer-deck-found-overrides = Overrides a check
answer-deck-found-secret = Secret file
answer-deck-found-outside = Outside the folder
answer-deck-found-settings = Agent or CI settings

## A card that came back

answer-deck-flag-changed = Not sent: the question changed ({ $parts }).
answer-deck-flag-changed-same = Not sent: the host asked again just then.
answer-deck-flag-changed-shown = This is the changed question ({ $parts }). Nothing was sent.
answer-deck-flag-returned = The agent did not take the answer and asks again.
answer-deck-flag-taken-back = You took your answer back. It was not delivered.
answer-deck-flag-maybe-decided = Its terminal waits no more: this may be decided already.
answer-deck-flag-old-link = Not sent: the host was connected again in between.
answer-deck-flag-link-lost = Not sent: the connection was lost.
answer-deck-flag-left = Not sent: the app left the screen.
answer-deck-flag-earlier = You answered this before the app was started again. That answer is void; the question still waits.
answer-deck-flag-read-failed = Not sent: the question could not be read again.
answer-deck-flag-refused = Not sent: the host refused it.
answer-deck-flag-busy = Not sent: too many answers were waiting.
answer-deck-flag-record = Not sent: this device could not record it first.
answer-deck-part-title = title
answer-deck-part-command = command
answer-deck-part-files = changes
answer-deck-part-details = details
answer-deck-part-options = options
answer-deck-part-choices = choices
answer-deck-part-context = what the agent said
answer-deck-part-folder = folder
answer-deck-part-other = another part

## Answers that had no effect, or may not have

answer-deck-note-terminal = Your “{ $choice }” did nothing: the terminal had decided already. “{ $title }”
answer-deck-note-gone-agent = Your “{ $choice }” did nothing: the agent was gone. “{ $title }”
answer-deck-note-unused = The agent did not use your “{ $choice }” and may still wait in its terminal. “{ $title }”
answer-deck-note-superseded = Your “{ $choice }” had no effect. “{ $title }”
answer-deck-note-not-sent = Your “{ $choice }” did not reach the agent; its question no longer waits. “{ $title }”
answer-deck-note-unseen = No receipt was seen for your “{ $choice }”. “{ $title }”
answer-deck-note-earlier = An answer you gave on { $host } before the app was started again had no effect.
answer-deck-note-earlier-unseen = No receipt was seen for an answer you gave on { $host } before the app was started again.
answer-deck-notes-clear = OK
answer-deck-notes-more = +{ $count } more
answer-deck-late-title = Not confirmed
answer-deck-late = Your “{ $choice }” was written, and nothing on the host has taken it yet. It may still arrive.
answer-deck-take-back = Take back
answer-deck-take-back-away = Connect { $host } to take it back.
answer-deck-unknown-title = Not known whether it was sent
answer-deck-unknown-sent = The connection was lost while “{ $choice }” was sent. It is not sent again. When the host is connected again, this is settled.

## The recommendation

answer-deck-recommendation-none = No recommendation yet
answer-deck-suggests = Claude suggests: { $answer }
answer-deck-suggests-nothing = No answer suggested
answer-deck-unverified = { $risk } · unverified
answer-deck-reason = Why Claude suggests it (unverified)
answer-deck-risk-low = Low risk
answer-deck-risk-medium = Medium risk
answer-deck-risk-high = High risk

## Choices

answer-deck-suggested = Suggested
answer-deck-lasting = Also allows it from now on
answer-deck-choice-unseen = { $count ->
    [one] 1 line not seen
   *[other] { $count } lines not seen
}
answer-deck-stops = Asks the agent to stop
answer-deck-write = Write what to do instead
answer-deck-tell-drafted = No, with the reason above
answer-deck-more-choices = { $count } more choices
answer-deck-also-allows = Yes also allows: { $grant }
answer-deck-alerts-title = Before you say Yes
answer-deck-outside = Outside the project: { $path }
answer-deck-other-directory = Another folder: { $path }
answer-deck-terminal-says = The terminal also says: { $line }
answer-deck-submit = Send: { $answers }
answer-deck-reply = Reply
answer-deck-reply-kept = Reply (kept)
answer-deck-cancel = Cancel: asks it to stop
answer-deck-no-terminal = This agent has no terminal here.
answer-deck-attach = No terminal here. On the host: { $command }
answer-deck-text = Your own words
answer-deck-send-text = Send
answer-deck-leave-field = Choices

## What happens next

answer-deck-confirm = Confirm: { $choice }
answer-deck-again-lasting = This also allows it from now on.
answer-deck-again-high-risk = High risk. Look once more.
answer-deck-again-flagged = Marked in yellow. Look once more.
answer-deck-again-marks = Something in it cannot be shown as it is.
answer-deck-again-not-seen = { $count ->
    [one] 1 line was never on the screen.
   *[other] { $count } lines were never on the screen.
}
answer-deck-again-not-said = The answer did not fit its button. Read all of it first.
answer-deck-incomplete = Answer every question first.
answer-deck-too-soon = Too soon. Pause, then press again.
answer-deck-no-number = No choice here has this number.
answer-deck-undo-late = Too late to undo. Keys do nothing until you pause.
answer-deck-slid = The finger slid away: nothing was pressed.
answer-deck-keys-again = Keys count again. Press once more.
answer-deck-unarmed = Nothing waits for a second step. Escape closes the deck.
answer-deck-typed-nowhere = What you type goes nowhere. R opens the text field.
answer-deck-text-left = Words of yours wait here. Reply shows them: send them, or clear them first.
answer-deck-two-steps = Choose with its number first; ⏎ then confirms.
answer-deck-not-shown = Not all of it was in sight yet. Go on to its end first.
answer-deck-composing = Finish the conversion first.
answer-deck-opening = Opening the terminal…
answer-deck-not-opened = The terminal could not be shown. Nothing was typed into it.
answer-deck-not-opened-why = The terminal could not be shown: { $why }
answer-deck-no-reply-now = This takes no answer now. What you type goes nowhere.
answer-deck-no-reply = This takes no words of your own. What you type goes nowhere.
answer-deck-spelled = Your answer, word for word
answer-deck-checking = Reading { $host } again…
answer-deck-void-changed = This question changed. Nothing was sent.
answer-deck-void-elsewhere = This was answered without this device. Nothing was sent.
answer-deck-void-gone = This no longer waits. Nothing was sent.
answer-deck-void-released = Another device gave this back to its terminal. It waits there.
answer-deck-void-delivered = Your answer was delivered after all.
answer-deck-void-written = Your answer stands on the host after all. It waits to be taken.
answer-deck-void-superseded = Your answer had no effect: the terminal had decided already.
answer-deck-void-gone-agent = Your answer had no effect: the agent was gone.
answer-deck-void-unused = The agent did not use your answer. It may still wait in its terminal.
answer-deck-void-no-effect = Your answer had no effect.
answer-deck-void-taken-back = You took your answer back. The question comes again.
answer-deck-void-not-sent = Your answer was not delivered. The question comes again.
answer-deck-void-settled = This answer is settled.

## Cards the deck cannot answer

answer-deck-notice-permission = { $app } asks for permission in its terminal
answer-deck-notice-question = { $app } asks a question in its terminal
answer-deck-notice-auth = { $app } needs you to sign in
answer-deck-notice-other = { $app } waits in its terminal
answer-deck-notice-explain = This one can only be answered in the terminal: what the program shows there is not known here.
answer-deck-notice-agent = An agent
answer-deck-unreadable-title = A question that cannot be shown
answer-deck-unreadable = The host published a question, but { $reason }. Answer it in the terminal.
