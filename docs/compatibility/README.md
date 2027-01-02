# Compatibility

These files say what works, in a form that programs can read as well:

| File | What it holds |
| ---- | ------------- |
| `capabilities.toml` | What Ferrix does with each IRCv3 capability |
| `features.toml` | What a person can do with Ferrix |
| `ferrixd-<version>.toml` | What a release of ferrixd offers |

A state is never a promise about the next one:

| State | Meaning |
| ----- | ------- |
| `planned` | Not there |
| `not-applicable` | Left out on purpose; the note says why |
| `implemented` | There, but no test covers it |
| `tested` | Covered by tests that need no server |
| `interoperable` | Covered by tests against a real ferrixd 1.18.0 |

Servers are `verified` or `unverified`.

Ferrix never decides by the version of a server. It uses a capability when the
server offers it, and does without when not.

`cargo xtask check` compares `capabilities.toml` with the code. The suite
`ferrixd` compares `ferrixd-1.18.0.toml` with a running server.
