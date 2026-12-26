# I8 verification (human checks)

## Follow the README on this Windows machine (I8 exit)

- **Item:** `./doctor.ps1 check` shows no `FAIL` row, and with `cargo serve` running, `https://axongw.local:44410/ready` answers in the browser without a certificate warning. The hosts entry and the trusted CA are already in place. Also read the README through and confirm that every path and command it names exists and the steps read in order.
- **Why an agent cannot:** a person must confirm the README reads through and the browser trusts the page.
- **Trigger:** I8 exit.
- **Related:** shares steps with [2026-12-21-i4-certificate-and-development-stack-verification.md](2026-12-21-i4-certificate-and-development-stack-verification.md).
- **Resolved (2026-12-26).** All 15 Windows doctor checks passed. The README first-run sequence was reviewed against local paths, operator commands, Cargo aliases and web scripts. With the Docker app profile stopped, native `cargo serve` returned `{"status":"ok"}` at `https://axongw.local:44410/ready` in Chrome without a certificate warning.
