# psn-mcp-rust

An unofficial PlayStation Network MCP server: ask Claude or another agent about your
profile, played games, trophies, friends and who is online. It only reads. Not
affiliated with Sony. Written in Rust with laravel-rust and rmcp, as a learning project.

## Use it

The server address is `https://psn.rogal.app/api/mcp`.

**Claude** (web, desktop, mobile): Settings, Connectors, Add custom connector. Paste the
address, choose Connect, then paste your PlayStation NPSSO on the page that opens.

**Claude Code:**

    claude mcp add --transport http psn https://psn.rogal.app/api/mcp

Then type `/mcp` and choose `psn` to sign in.

**Getting an NPSSO:** sign in at [playstation.com](https://www.playstation.com), open
<https://ca.account.sony.com/api/v1/ssocookie> and copy what it shows. Treat it like a
password.

Read the [privacy note](https://psn.rogal.app/privacy) first: whoever runs a
server holds access to the accounts connected to it. If something fails, ask your agent to report the problem: it gives you a link to a
filled-in GitHub issue for you to check and submit. To reconnect or delete your
account, open `/psn`.

Only the Claude and ChatGPT connectors and apps on your own machine can ask for access.

## Run your own

See [DEPLOY.md](DEPLOY.md).

## Licence

[MIT](LICENSE). Questions and problems: open a GitHub issue.

## Credits

The PlayStation side is a Rust port of part of [psn-mcp](https://github.com/tmrp/psn-mcp)
(MIT), which did the work of finding out how Sony's API behaves. See
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
