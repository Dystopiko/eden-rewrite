# `eden-rewrite/redesign`

> An integrated system built specifically for Dystopia (or any Minecraft server community),
  originally to bridge the gap between its Discord guild and Minecraft server.

This branch contains the revised architecture of **Eden System**, because its original legacy codebase
was hurriedly implemented for Season 4 and suffered from structural and user experience
limitations. Therefore, this branch addresses the issues Dystopia players experienced while using
Eden, and its new architecture in **Eden v3** will hopefully last for a long time.

## License

Eden System and its crates are licensed under the [GNU Affero General Public License v3.0](LICENSE.txt),
except for [`eden-signals`](crates/eden-signals) and [`erased-report`](crates/erased-report), which
are both licensed under the MIT License (see [`eden-signals/LICENSE.txt`](crates/eden-signals/LICENSE.txt)
and [`erased-report/LICENSE.txt`](crates/erased-report/LICENSE.txt)).

## Issues

1. Players have to **memorize or copy a random 4-word generated code** and message it directly to
   the Eden bot on Discord within a short period of time. This adds friction and confusion for all
   players because they have to read the entire step-by-step process.

2. Eden, since its first version, has no administrative Web UI to handle special account linking
   and manage settings. The lead maintainer of Eden has to do all of the special interventions,
   which wastes time not only for the lead maintainer, but also for the staff and players.

3. Eden v2 was hurriedly developed prior to the Season 4 launch, so technical debt and complexity
   accumulated throughout the codebase.

4. Eden v2 was originally developed to allow Discord guilds outside Dystopia to add Eden for its
   auto-response features, which adds complexity to implementing new features.

5. Every HTTP route uses the same shared bearer token, including EdenMC operations and
   administrative settings or member changes. Eden cannot identify the caller, enforce staff roles,
   or limit a compromised server token to Minecraft-only permissions.

6. Session requests ignore the documented `Idempotency-Key` header. Retried requests can repeat
   rate-limit accounting and enqueue duplicate login events instead of returning the original result.

7. Session authorization only checks whether the Minecraft account exists, whether its edition
   matches, and whether guest access is enabled. It cannot enforce maintenance access, community
   bans, blocked networks, or approval of an unfamiliar IP address.

8. Discord membership synchronization is incomplete. Eden does not handle member joins or removals,
   and removing the configured member or contributor role does not remove existing database access.
   Restarts also skip synchronization after guild settings have been initialized.

9. Initial member synchronization is skipped entirely once a guild reaches 1,000 members instead
   of paginating Discord's member endpoint, leaving large communities dependent on manual repair.

10. Background jobs are claimed as `running` before execution without recovering abandoned jobs
    after a crash. Some jobs also commit database effects before Discord delivery, so retries can
    repeatedly fail on existing records while the intended notification is never sent.

11. Account-link cancellation paths enqueue their cleanup inside a transaction but return without
    committing it. A code exposed in the guild, or submitted by an unregistered Discord user, can
    therefore remain valid until it expires even after Eden says it was cancelled.

12. Community-specific behavior remains embedded in the implementation, including Dystopia-only
    account-link messages and novelty auto-response features. These concerns are coupled to the core
    Discord and Minecraft services instead of being optional configuration or extensions.

## New Architecture

In this new architecture, Eden will have both a frontend web application (specifically the admin
dashboard) and a Rust backend, while keeping the goal of bridging gaps between the community's
Discord guild and its Minecraft server.

Unlike previous versions of Eden, v3 targets ONLY one Discord guild and does not tie any naming
back to Dystopia. The community can customize their name to their liking.

### Background Jobs

Eden v3 stores background jobs in PostgreSQL. A job is enqueued in the same transaction as the change
that needs it, so it is committed or rolled back together with that change. Workers lease a job while
they run it, so a job abandoned by a crashed worker is recovered after its lease expires.

### API Authorization

EdenMC credentials must only authorize Minecraft integration routes. Administrative routes require
an authenticated Discord member whose current guild roles grant the requested permission. Every
administrative mutation must record the actor, action, target, and timestamp for auditing.

### Discord Member Reconciliation

Eden must process member joins, updates, removals, and relevant role changes. Losing membership or
a privileged role must revoke the corresponding access. Startup reconciliation must paginate the
entire guild and repair missed events instead of relying only on the initial gateway payload.

### Reliable Side Effects

API retries and retried background jobs must not duplicate state changes. Consumers must persist a
stable operation identifier, make database mutations atomic, and finish a job only after its
required effects are complete. Interrupted work must remain recoverable, including account-link
expiration and Discord notifications that fail after a database write.

### API Errors

API errors should remain the same.
```json
{
    "code": "READONLY_MODE",
    "message": "{EdenAliasName} is currently in read-only mode."
}
```

### General Community Alerts (`POST /alerts`)

Instead of EdenMC sending only one type of alert for every event to the Eden API, Eden v3 allows
multiple alert types, including the original "admin executed command" alert. The only difference in
this new request body for the original AEC alert is the added `type` field.

```json
{
    "type": "mc_executed_command",
    "command": "/kill @a",
    "executor": { .. }
}
```
<small>
    <a href="https://github.com/Dystopiko/eden-rewrite/blob/5acf2c509b77c9548e878e64976b1def07fdaf24/crates/eden-api-types/src/logs/commands.rs#L8-L10">
        This schema is based from the new `/logs/commands` request body in the rewritten version of
        Eden. Only EdenMC authenticated tokens can execute this!
    </a>
</small>

---

### Graceful Shutdown (`ShutdownSignal`)

In Eden v3, concurrent services (the Axum API server, Twilight Discord gateway worker, and
background job pools) coordinate graceful shutdown through
[`ShutdownSignal`](crates/eden-signals/src/shutdown.rs) in `crates/eden-signals`.

`ShutdownSignal` wraps a `tokio::sync::watch` channel (`Sender<bool>`) so multiple services can
receive the same broadcast notification when `initiate()` is called (for example, on `SIGINT` or
`SIGTERM`):

- `wait().await` suspends the calling task until `initiate()` triggers shutdown.
- `run_or_cancel(future).await` races a future against shutdown with `tokio::select!`. It returns
  `Some(output)` if the future finishes first, or `None` if shutdown fires first.
- `try_run_or_cancel(future).await` is a helper for futures returning `Result<T, E>`. It returns
  `Ok(None)` if shutdown interrupts the future.

---

Some events can be distributed to everyone, like this one, but they require the member
associated with the token to be a community administrator or staff member:
```json
{
    "type": "server_okay",
    "timestamp": "2020-01-01T00:00:00Z"
}
```

### Session Request Process (`POST /minecraft/login`)

When a player tries to join the Minecraft server, `EdenMC` sends a session request to the Eden
backend to decide whether to allow or reject the connection:

1. If an administrator or staff disables **Enable Access** in settings, all regular players are
   automatically rejected upon join. Only authorized administrators and staff members
   (identified by UUID) are allowed to connect.

2. For players who have linked their Discord account, connection is permitted if:
   - They are not banned from the community by an administrator or staff member.
   - The client's IP address is not explicitly blocked via CIDR security rules made by either the
     administrators or the player.

3. For players who have not linked a Discord account, connection is permitted if:
   - **Guest Access** is enabled in the community's server settings.
   - The client's IP address is not blocked.
   - They are not banned by an administrator or staff member.

4. If a linked member connects from an IP address that does not match their trusted CIDR list
   (and is not blocked), the session is rejected. Eden sends a notification via Discord DM
   prompting the member to approve or reject the new IP address.

5. Only EdenMC tokens can perform this route!

#### Assumptions and Limitations

Eden assumes that:

- Communication between EdenMC and the Eden backend is securely authenticated.
- Loopback and private subnets must be rejected automatically (to prevent proxy IP trust leaks).
- Untrusted IP verification DMs are rate-limited.
- Ban checks evaluate player UUIDs, linked Discord IDs, and historical IP/CIDR subnets to prevent
  banned users from evading bans via unlinked guest accounts.
- Session requests use an `Idempotency-Key` header and atomic PostgreSQL transactions to prevent
  race conditions during rapid reconnect attempts.
- A whitelisted proxy server is responsible for checking the user's IP address via the Eden API.

### Revised Minecraft Account Linking Flow (`POST /minecraft/link`)

*This section assumes that an unidentified player has a Discord account and has joined the community's Discord guild.*

1. Java Edition players will click a link that starts the Discord OAuth2 process. Once the OAuth2
   process completes, the player is automatically linked to their Discord account, with no
   additional input required.

2. Clickable links are not supported in Bedrock. To solve this, unidentified Bedrock players have
   to memorize 4 to 6 random lowercase rainbow colors separated by spaces (like: `red orange blue green`).

3. As a frictionless alternative, Bedrock players can choose `Web Link`, where Eden
   generates a short, easy-to-type URL (e.g. `eden.memothelemo.xyz/link/A8k9`). Opening this link
   in any browser should redirect to Discord OAuth2, linking their account automatically upon
   authorization.

   **The linking session code must be within the custom alphabet designed to remove ambiguity of
   similar looking characters**:
   ```
   23456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjklmnpqrstvwxyz
   ```

4. To keep behavior consistent across all versions of Eden, linking multiple Minecraft accounts
   (Java or Bedrock) to one Discord account is still allowed, unless disabled by a server
   administrator (via either the multiple-account linking or global account linking option).

5. Every challenge will time out if there's no activity within 10 minutes.

6. If the associated token found in the `Authorization` header is not from the EdenMC server, the
   member must log in to the community's Minecraft server.
