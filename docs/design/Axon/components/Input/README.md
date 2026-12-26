Text inputs, secret fields and selects for provider, key and settings forms.

**The consumer provides:** a `<label>` tied to the control, the control inside `ax-input`, optional helper text (`ax-help`) and an error message (`ax-help--err`, prefixed with ✕) when invalid.

- `ax-input--mono` for identifiers, keys, URLs and model ids.
- Secret fields: `type="password"`, a lock icon, a `sealed` adornment, and helper text saying the key can't be shown again. After save, show only the masked prefix (`gsk_••••3f9a`).
- Invalid: `data-invalid` on the wrapper, `aria-invalid` on the control, and the reason in words.
- Borders use `line-strong` so empty fields stay visible; focus draws the 2px `focus` ring.

**Don't** validate on every keystroke for keys or URLs — test on blur or with an explicit Test connection button.
