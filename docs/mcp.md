# MCP server

Tradstry is a remote MCP server for ChatGPT, Claude (claude.ai, Desktop, mobile and Claude Code) and any other MCP client.

It is served by the backend at `{MCP_PUBLIC_URL}/mcp`, which is `https://mcp.tradstry.com/mcp` in production. Users sign in with their Tradstry account through Stytch Connected Apps. The code is in `backend/src/mcp/`, and the design and its research are in `docs/plans/2026-12-12-feature-conversational-mcp-plan.md`.

## Connecting

| Client | How |
| --- | --- |
| Claude Code | `claude mcp add --transport http tradstry {MCP_PUBLIC_URL}/mcp`, then `/mcp` → tradstry → Authenticate |
| claude.ai, Desktop, mobile | Settings → Connectors → Add custom connector, URL `{MCP_PUBLIC_URL}/mcp` (needs a public HTTPS URL) |
| ChatGPT | Settings → Apps → Developer mode → Create app, URL `{MCP_PUBLIC_URL}/mcp`, authentication OAuth (public HTTPS URL) |

Locally, `make backend` serves `http://localhost:7900/mcp` when `STYTCH_ISSUER` is set. Claude Code works against that directly. claude.ai and ChatGPT need a public HTTPS tunnel, with `MCP_PUBLIC_URL` set to the tunnel's origin.

## Sign-in

1. **Discovery.** A call without a token gets `401` with `WWW-Authenticate: Bearer resource_metadata="…", scope="tradstry:read"`.
   - The protected resource metadata is served at both `/.well-known/oauth-protected-resource` and `…/mcp`.
   - It names the Stytch custom domain (`STYTCH_ISSUER`) as the only authorization server.
2. **Registration.** The client registers with Stytch, by Client ID Metadata Document where it can and by Dynamic Client Registration otherwise.
3. **Consent.** It sends the user to the website's `/oauth/authorize` page, which uses Stytch's headless consent calls.
4. **Every request.** Each MCP request must carry a Stytch Connected App access token. The backend checks it locally against Stytch's keys. The token must:
   - be issued by the custom domain;
   - name the project ID in `aud` (Stytch does not add the MCP URL);
   - be a Connected App token, not a website session token;
   - carry `tradstry:read`;
   - belong to an existing Tradstry account.
5. **Writes.** `journal_trade`, `manage_playbook` and `save_plan` require `tradstry:write` and a verified `client_id` on the V2 allowlist.
   - Without it, the call gets `403` with `error="insufficient_scope", scope="tradstry:read tradstry:write"`, so Claude can ask for more permission.
   - The HTTP check may end the request before dispatch. Handlers also check permission and issue a challenge in `_meta["mcp/www_authenticate"]` if reached.
   - `MCP_V2_WRITE_CLIENTS` is a comma-separated list of approved Connected App IDs. An empty list disables all writes. Even a token with both scopes gets `403 consent_required` if its client is unapproved. An ID alone cannot establish fresh consent. Only add registrations with verified renewed grants for every user, or dedicated new registrations that cannot issue legacy grants.
   - Each tool lists its scopes in `_meta.securitySchemes`.

Stytch grants a scope only when the user's role covers it. Every new account gets the `trader` role (`trading:read` and `trading:write`) when it is created.

## V2 tools

| Tool | Modes and purpose | Access |
| --- | --- | --- |
| `get_overview` | Workspaces, stored balances and source, open position counts, active label counts, performance, review coverage and execution volume | Read |
| `get_trades` | `search` including playbook/edge/tactic filters, `detail`, `positions`, `review_queue` | Read |
| `get_playbooks` | `list`, `detail` including archived edge/tactic definitions and optional performance, `labels` including usage | Read |
| `analyze` | `breakdown` by a journal dimension, `period_review` for a recap, `playbooks` for results by strategy and adherence | Read |
| `plan_trade` | `size`, `list`, `detail` for position plans | Read |
| `journal_trade` | Append a note, add tags and mistakes, update Market or risk, assign or detach one playbook and record checklist answers | Write |
| `manage_playbook` | Choose target `playbook` or `label` and action `create`, `edit`, `archive` or `restore` across workspaces | Write |
| `save_plan` | `create` a position plan or `link` it to a trade and copy stop and risk together | Write |

ChatGPT or Claude runs the conversation. Tradstry validates records and calculates the results. It never places orders or calls a broker to refresh a balance. The three prompts are `weekly_review`, `premarket_plan` and `trade_postmortem`.

### Read a journal

- Read `structuredContent` or the JSON text following the summary. The envelope has `status`, `scope`, `data`, `missing`, `nextActions`, `warnings` and `asOf`. Inputs use snake_case and result fields use camelCase. Amounts are decimal USD strings. Win rates and checklist scores are fractions.
- Choose a workspace by ID or unique name. Omit it or use `*` for aggregate reports. For sizing or a review queue, ask the trader to choose if multiple workspaces exist. Strategies and labels belong to the user across workspaces.
- Periods are `today`, `1w`, `1m`, `3m`, `6m`, `ytd`, `1y` and `all`. Overview and breakdown default to one month, period reviews to one week and playbook comparisons to all history. Periods use New York calendar days. Results use close time. Volume counts actual execution value including open trades, with capital deployed counting entries only.
- Search dates are inclusive. Use `date_basis` of `opened` (default), `closed` or `executed`. Reuse `nextCursor` as `cursor` with identical filters. Page size defaults to 20 and is capped at 50. Trade detail pages fills separately via `fillPage.nextCursor`. Use `nextOffset` as `offset` to continue note or guidance text.
- Search with an edge card ID in `edge_id`, optionally with a tactic card ID in `tactic_id`. These are card IDs, not global label IDs. Archived or deleted cards still match saved trade selections. `edge_id: "none"` matches assigned playbooks with no edge selections and excludes unassigned trades; use `review_status: "unassigned"` for those. Responses echo `edgeFilter` and `tacticFilter`; changed filters require a fresh cursor.
- Start with `get_trades({"mode":"review_queue","workspace":"Paper"})`. The default is today. Ask about the first trade. Include skipped or already handled IDs in `skip_ids` on refresh. Skip is conversational. An unassigned trade can have a note and a complete review can lack one.
- Look up an exact playbook using `get_playbooks({"mode":"list","name":"Volume setups"})`, then request `detail` with `playbook_id`. `structure` lists edge/tactic summaries. Pass `edge_id` to read `selectedEdge` rules, and both `edge_id` and `tactic_id` to read `selectedTactic` rules. Archived cards remain readable. Each tactic owns rules only within its edge; the same label may have different rules in another edge.
- Ask which edges and tactics were actually used. Pass `selections: [{"edge_id":"<edge card ID>","tactic_ids":["<tactic card ID>"]}]` to detail for the combined `effective` checklist. Multiple tactics and edges may be selected. Playbook rules appear once, each selected edge contributes its shared rules once, and each selected tactic contributes its own rules. `ruleGroups` identifies their sources. Check `assignable` before applying. Never copy combined effective rules into a definition edit. For an assigned trade, read its saved checklist from trade detail; later edits/deletions do not change it.
- Compare execution with `analyze({"mode":"playbooks","adherence":"all_followed","rank_by":"average_net"})`. Rank by `net`, `average_net` or `win_rate`. Use each group's `selected` and sample size. Complete reviews with a broken rule, pending reviews and all-skipped reviews stay separate. Rule observations overlap. An association cannot establish a cause.

### Save one instruction

Read an `operationId` and the current target revision first. Example of a first assignment using a trader's explicit answers, with placeholders for values returned by reads.

```json
{
  "operation_id": "<operationId>",
  "command": {
    "trade_id": "<id>",
    "revision": "<revision>",
    "playbook": {
      "action": "apply",
      "playbook_id": "<playbook ID>",
      "version": 1,
      "selections": [{"edge_id": "<edge card ID>", "tactic_ids": ["<Volume Support card ID>", "<Whole Number card ID>"]}],
      "edge_ids": [],
      "entry_tactic_ids": []
    },
    "answers": [{"rule_id": "<rule ID>", "state": "followed"}],
    "market": "trending"
  }
}
```

Pass all active default label IDs from the selected effective definition. Use empty defaults only when there are none. Answer by stable rule ID with `followed`, `broken`, `not_applicable` or explicit `clear`. Omit unchanged fields. Use `save_partial: true` only on an explicit instruction to save an incomplete set. `tags` and `mistakes` resolve existing names. `create_tags` and `create_mistakes` permit creation. Historical behavior ratings remain readable. New edges and entry tactics come from the playbook. Global label merge and deletion stay on the website.

For example: “Journal High Volume using Volume Support and Whole Number; I followed every rule except the Whole Number entry.” Read the combined checklist, clarify any ambiguous rule, and save only stated answers. Reapplying the same selected card IDs (in any order) preserves the saved checklist, even if those cards were later archived/deleted. Changing selections confirms before clearing all old answers.

`manage_playbook` keeps both target and action fields. Its definition accepts `structure` edge patches and nested `tactics` patches with `action: create|edit|archive|restore|delete`. Create supplies a `label_id` of the correct kind; use target=label to create a catalog name first if needed. Card IDs returned by the server differ from label IDs. Omitted cards survive; Delete explicitly removes a card and, for an edge, its tactic cards. Saved trade reviews remain unchanged. Archive is reversible. Position changes move a card to its zero-based destination in command order. All changes use the parent playbook version and replacement confirmation.

Rules use unique IDs throughout a playbook. Each supplied rule array replaces its whole ordered section. To share a tactic rule with its edge, remove it from the tactic section and add the same ID/text to the edge section in one edit. Include any other existing rules in the changed sections. For a tactic with one entry rule and an edge with no entry rules:

```json
{
  "operation_id": "<fresh operationId>",
  "command": {
    "target": "playbook",
    "action": "edit",
    "id": "<playbook ID>",
    "version": 3,
    "fields": {
      "structure": [{
        "action": "edit",
        "id": "<edge card ID>",
        "fields": {
          "entry_rules": [{"id": "<existing rule ID>", "text": "<unchanged text>"}],
          "tactics": [{
            "action": "edit",
            "id": "<tactic card ID>",
            "fields": {"entry_rules": []}
          }]
        }
      }]
    }
  }
}
```

The reverse move restores that rule to the tactic and removes it from the edge. Sharing across the whole playbook moves it into top-level entry_rules/exit_rules. Duplicate IDs left in two sections are rejected without saving.

`analyze` in playbooks mode returns parent totals, nested edge groups and their tactic groups. A trade contributes once to the parent and once to each selected edge/tactic, so child totals overlap and must not be added. Optional edge_id and tactic_id choose the selected performance/ranking result; edge_id="none" is the shared-only group. Tactic adherence includes its own rules and shared playbook/edge rules, excluding sibling tactics. Coverage remains period-wide. No tool or permission scope is added.

For position plans pass the same nested `plan` object to `plan_trade` in size mode and `save_plan` in create mode. When saving a preview supply its `calculationFingerprint` as `calculation_fingerprint`. A changed basis triggers a new preview. Linking requires `plan_id`, `plan_revision`, `trade_id` and `trade_revision`.

1. Save clear additions immediately. For `needs_input`, ask for the missing information. No domain change has committed.
2. For `confirmation_required`, show what changes and wait for explicit approval. Only then repeat the identical request with the returned `confirmationToken` in top-level `confirmation_token`. The token expires after ten minutes. A repeated preview invalidates the earlier token. Keep host approvals enabled because the server cannot see a trader's reply.
3. On `saved` or `unchanged`, keep the receipt. After a timeout or `unknown`, retry the same command and operation ID. A committed retry returns `replayed` with the original receipt. Never start a new operation to recover an uncertain save. On conflict, reload and resolve the change with the trader.
4. Operation IDs are UUIDv7 values valid for 30 days. The server stores only digests, expiration and minimal receipts by user and verified client. Cleanup runs in small batches. Never log request bodies, notes, tokens or confirmation data.

### Migrate existing callers

The hierarchy contract replaces `variations` and `variation_id` with nested `structure` patches and multi-tactic `selections`. Refresh client tool definitions before calling the new inputs. Saved flat checklist reads remain available; there is no automatic interpretation of variation rules as tactic rules.

The archived Go catalog and earlier eleven-tool Rust catalog have no compatibility aliases. Replace `find_trades`, `get_trade` and `open_positions` with `get_trades` modes. Use `analyze` for `review_period`, `plan_trade` for `size_position` and `list_plans`, and `save_plan` for `link_plan`. Rewrite all writes to use the command envelope. Remove direct per-trade edges, tactics and historical rating inputs.

## Adding a tool

1. Add `src/mcp/tools/<name>.rs`. In it, write an `impl TradstryMcp` block marked `#[tool_router(router = <name>_router, vis = "pub(super)")]`, with one `#[tool]` method.
   - Mark it `meta = reads()` or `meta = writes()`.
   - Give it honest `annotations`.
2. Register the module and add `Self::<name>_router()` in `tools/mod.rs`.
3. The HTTP guard derives write access from the registered read-only annotation. Write handlers must also call `self.require_write(caller)` before preparation and use `operations::execute`.
4. Cover it in `tests/mcp.rs`.

## Deploying

Follow [the release process](deploy.md). Production cutover requires separate authorization.

1. Record the candidate revision, environment, origin, path, negotiated protocol, server version and granted scope names. Compare every authenticated discovery page with the eight tools and three prompts above. The archived plugin advertised 85 tools. If direct discovery still shows those, check the deployed revision and routing. If only a client shows them, refresh its definitions and reconnect. Identity or offline grants alone cannot read the journal.
2. Use fresh ChatGPT and Claude connections on an isolated test deployment. For each, record a read, read-only sizing, a denied write, renewed consent, a synthetic save, a declined and an approved replacement, another user's denial, revocation and refresh in two website windows. Keep the public endpoint and existing connections unchanged until these checks pass.
3. After approval, notify affected users through an approved channel. Publish updated consent before enabling writes. Use the GitHub release pipeline and coordinate the website build. Refresh client definitions and reconnect to authorize V2. Verify production discovery and one read. Restrict any write check to a designated test connection.
4. On failure disable writes, reconcile uncertain saves against receipts and revert only to a verified Rust build compatible with the current migrations and user data. Otherwise keep MCP disabled. Never restore the archived server or roll back trader records.

Deployment settings

- **DNS and proxy:** point `mcp.tradstry.com` at the backend. `deploy/Caddyfile` already proxies it.
  - Set `MCP_PUBLIC_URL=https://mcp.tradstry.com` and `STYTCH_ISSUER` to the custom domain.
  - The host from `MCP_PUBLIC_URL` is added to rmcp's allowed `Host` list. Any other host is refused.
- **Stytch Connected Apps (production project):**
  - set the Authorization URL to `https://tradstry.com/oauth/authorize`;
  - turn on DCR and CIMD;
  - allow the scopes `openid email profile offline_access tradstry:read tradstry:write`;
  - set up the RBAC resource `trading`, the two custom scopes and the `trader` role as in test.
- **Network:** Anthropic connects from `160.79.104.0/21`, and ChatGPT from OpenAI's connector ranges. Don't put a WAF in front of `/mcp` or `/.well-known/*` that blocks them.
- **Response times:** Claude allows 10 seconds for discovery. The metadata routes are static, and the token endpoints are Stytch's.
