Buttons for every action in the web and Flutter clients: `ax-btn` plus one variant class.

**The consumer provides:** a `<button>` (or Flutter `FilledButton` / `OutlinedButton` / `TextButton` themed from these tokens), a sentence-case verb label, and optionally a 16px icon before the label.

| Variant | Class | Use |
| --- | --- | --- |
| Primary | `ax-btn--primary` | The one main action of a view: Add provider, Send, Approve. `accent` fill, `on-accent` label. One per view. |
| Secondary | `ax-btn--secondary` | Everything else that changes state: Rotate key, Test connection. `raised` fill, `line` border. |
| Ghost | `ax-btn--ghost` | Low-weight actions in toolbars and rows: Cancel, Copy curl. |
| Danger | `ax-btn--danger` | Destructive actions: Revoke key, Disable user, Delete chat. Always confirm in a dialog that names the object. |

Sizes: default 34px high, `ax-btn--sm` 28px for table rows, `ax-btn--icon` square (give it an `aria-label`). Mobile: 44px minimum touch height.

**Do** keep labels to a verb plus object. **Don't** put two primary buttons side by side, use `accent` for destructive actions, or show a spinner without text — disabled buttons say what is happening ("Saving…").
