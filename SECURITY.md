# Security Policy

## Credential Storage

- `s3fast` stores `secret_access_key` and `session_token` values **exclusively** in your operating system's native credential manager via the `keyring` crate:
  - **Windows**: Windows Credential Manager
  - **macOS**: Keychain Services
  - **Linux**: Secret Service (GNOME Keyring / KDE KWallet via `zbus`)
- Secrets are never written to `accounts.json`, `transfers.json`, `session.json`, or `crash.log`. If the OS credential store is unavailable, saving account credentials fails cleanly rather than falling back to plaintext disk storage.

## Reporting a Vulnerability

If you discover a security vulnerability in `s3fast`, **please do not open a public GitHub issue**.

Instead, use GitHub's private Security Advisory feature ("Report a vulnerability" under the repository's **Security** tab) and include:
- A clear description of the vulnerability and potential impact.
- Steps to reproduce or a proof of concept.
- Your OS and `s3fast` version.

We will acknowledge reports promptly and coordinate a fix before public disclosure.
