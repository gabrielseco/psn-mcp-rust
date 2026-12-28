# Running your own copy

## Run

    cp .env.example .env
    cargo run -- migrate
    cargo run -- serve

The MCP endpoint is `http://localhost:8000/api/mcp`.

## Deploying on Fly

`https://psn.rogal.app`, one machine in `fra`. The database is a file on its
volume, so never run a second machine.

A push to `main` deploys by itself once the tests pass. To release by hand:

    fly deploy --ha=false

CI needs a deploy token in the `FLY_API_TOKEN` secret. It lasts a year; to renew it:

    fly tokens create deploy -a psn-mcp-rust -x 8760h | gh secret set FLY_API_TOKEN

If the app's IP addresses change, update `TRUSTED_PROXIES` in `fly.toml`. Until then
all callers share one rate limit.

### Setting it up again

    fly apps create psn-mcp-rust      # or another name, then change it in fly.toml (3 places)
    fly volumes create psn_data --region fra --size 1
    fly secrets set APP_KEY="base64:$(openssl rand -base64 32)"
    fly secrets set CONTACT="you@example.com"   # optional, shown on /privacy

## Operating it

To cut off every approved app, run `psn-mcp oauth:revoke`; to delete every stored
PlayStation token, `psn-mcp psn:disconnect`. On Fly:
`fly ssh console -C "sh -c 'cd /app && setpriv --reuid=nobody --regid=nogroup --clear-groups ./psn-mcp oauth:revoke'"`.

## Test

    cargo test
