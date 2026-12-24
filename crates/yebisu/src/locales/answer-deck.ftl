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
answer-deck-keys = 1–9 choose · ⏎ suggested · R reply · T terminal · U undo · → later
answer-deck-hold-left = Goes back to the terminal in { $count } min

## After the last card

answer-deck-empty = No question is waiting.
answer-deck-empty-read = No question on the hosts that were read.
answer-deck-done = All questions are answered.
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
answer-deck-loading = Reading { $host }…
answer-deck-host-offline = { $host } is not connected: its questions are not here.
answer-deck-host-none = { $host }: no default session is running, so its questions cannot be read.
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
answer-deck-asked-tonight = { $kind } · asked { $count } times tonight
answer-deck-same-command = Same command as the last card

## What is asked

answer-deck-other-folder = Runs in another folder. The agent was started in { $folder }
answer-deck-command = Command
answer-deck-agent-note = The agent says about it
answer-deck-files = { $count } files
answer-deck-changes = { $path }  +{ $added } −{ $removed }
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
answer-deck-flag-old-link = Not sent: the host was connected again in between.
answer-deck-flag-link-lost = Not sent: the connection was lost.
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

answer-deck-note-terminal = The terminal had already decided “{ $title }”. Your “{ $choice }” did nothing.
answer-deck-note-gone-agent = The agent of “{ $title }” was gone. Your “{ $choice }” did nothing.
answer-deck-note-unused = The agent did something else with “{ $title }”. Your “{ $choice }” did nothing.
answer-deck-note-superseded = Another decision came first for “{ $title }”. Your “{ $choice }” did nothing.
answer-deck-note-not-sent = “{ $choice }” for “{ $title }” was not sent: it no longer waits.
answer-deck-note-unseen = No receipt was seen for “{ $choice }” for “{ $title }”.
answer-deck-notes-clear = OK
answer-deck-late-title = Not confirmed
answer-deck-late = Your “{ $choice }” was written, and nothing on the host has taken it yet. It may still arrive.
answer-deck-take-back = Take back
answer-deck-unknown-title = Not known whether it was sent
answer-deck-unknown-sent = The connection was lost while “{ $choice }” was sent. It is not sent again. When the host is connected again, this is settled.

## The recommendation

answer-deck-recommendation-none = No recommendation yet
answer-deck-suggests = Claude suggests (unverified): { $answer }
answer-deck-reason = Why Claude suggests it (unverified)
answer-deck-risk-low = Low risk
answer-deck-risk-medium = Medium risk
answer-deck-risk-high = High risk

## Choices

answer-deck-suggested = Suggested
answer-deck-lasting = Also allows it from now on
answer-deck-choice-unseen = { $count } lines not seen
answer-deck-stops = The agent stops and waits
answer-deck-write = Write what to do instead
answer-deck-tell-drafted = No, with the reason above
answer-deck-more-choices = { $count } more choices
answer-deck-outside = Outside the project: { $path }
answer-deck-other-directory = Another folder: { $path }
answer-deck-terminal-says = The terminal also says: { $line }
answer-deck-submit = Send: { $answers }
answer-deck-reply = Reply
answer-deck-reply-kept = Reply (kept)
answer-deck-cancel = Cancel
answer-deck-no-terminal = This agent has no terminal here.
answer-deck-attach = No terminal here. On the host: { $command }
answer-deck-text = Your own words
answer-deck-send-text = Send
answer-deck-leave-field = Choices

## What happens next

answer-deck-confirm = Confirm: { $choice }
answer-deck-again-lasting = This also allows it from now on.
answer-deck-again-high-risk = High risk. Look once more.
answer-deck-again-flagged = Marked above. Look once more.
answer-deck-again-marks = Something in it cannot be shown as it is.
answer-deck-again-not-seen = { $count } lines were never on the screen.
answer-deck-incomplete = Answer every question first.
answer-deck-text-left = This choice takes no text. Send your words, or clear them first.
answer-deck-two-steps = Choose with its number first; ⏎ then confirms.
answer-deck-checking = Reading { $host } again…
answer-deck-void-changed = This question changed. Nothing was sent.
answer-deck-void-elsewhere = This was decided elsewhere. Nothing was sent.
answer-deck-void-gone = This no longer waits. Nothing was sent.

## Cards the deck cannot answer

answer-deck-notice-permission = { $app } asks for permission in its terminal
answer-deck-notice-question = { $app } asks a question in its terminal
answer-deck-notice-auth = { $app } needs you to sign in
answer-deck-notice-other = { $app } waits in its terminal
answer-deck-notice-explain = This one can only be answered in the terminal: what the program shows there is not known here.
answer-deck-notice-agent = An agent
answer-deck-unreadable-title = A question that cannot be shown
answer-deck-unreadable = The host published a question, but { $reason }. Answer it in the terminal.
