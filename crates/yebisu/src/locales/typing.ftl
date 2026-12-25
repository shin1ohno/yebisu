typing-setting = Show typing at once
typing-setting-detail = Draws what you type before the server answers, then confirms or corrects it. Where typing does not show, such as a password, nothing is drawn.
typing-setting-off = Off
typing-setting-on = On
typing-unconfirmed = { $keys ->
    [one] 1 keystroke not confirmed for { $seconds } s
   *[other] { $keys } keystrokes not confirmed for { $seconds } s
}
typing-unanswered = No answer from the server for { $seconds } s
typing-report-copy = Copy typing counts
typing-report-reset = Reset typing counts
typing-report-off = Show typing at once is off.
typing-report-since-start = Typing since the app started, { $minutes } min
typing-report-since-reset = Typing since Reset, { $minutes } min
typing-report-keys = Keys: { $count }
typing-report-shown = Shown at once: { $count }
typing-report-confirmed = Confirmed: { $count }
typing-report-corrected = Corrected: { $count }
typing-report-held-back = Held back, echo not proven: { $count }
typing-report-unguessed = Not guessed: { $count }
typing-report-confirm-time = Time to confirm: p50 { $p50 }, p95 { $p95 }
typing-report-ready = Key to ready to draw: p50 { $p50 }, p95 { $p95 }, max { $max }
typing-report-painted = Key to end of paint: p50 { $p50 }, p95 { $p95 }, max { $max }
typing-report-glass = The screen lights up one refresh after the end of paint.
