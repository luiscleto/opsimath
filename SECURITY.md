# Security

opsimath runs configured AI agent CLIs, runs lesson lab checkers through
`sh -c`, and opens links, attachments and lab folders the learner picks.
Security reports are most useful where those boundaries can be crossed without
the learner's action — for example, command injection, path traversal outside
the vault, unsafe file or URL opening, or an agent bypassing session and
evidence guards.

## Reporting a vulnerability

Report vulnerabilities privately through GitHub's **Report a vulnerability**
button on the repository's **Security** tab. Do not open a public issue.
Include the steps to reproduce and the version or commit you tested.
