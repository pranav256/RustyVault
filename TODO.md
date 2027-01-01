# Razkeep credential and agent roadmap

Updated January 1, 2027. This is the requested implementation backlog. Checked items describe implemented behavior in this checkout; unchecked items remain planned. No independent security audit is claimed.

## Product goal

Use Razkeep as the main place on a laptop to import, find and manage passwords and API keys, including their websites and provider details. MCP is optional and starts off. Enabling it grants no access by itself. The person chooses individual credentials for each authenticated local or remote agent; repeated operations within that saved permission run without another prompt while secret values stay outside model messages and tool results. The desktop app and browser extension work without MCP.

The intended users are people who repeatedly need to give coding or browser agents access to accounts and services. The first complete release must demonstrate both a local agent and a remote agent using a synthetic credential through the same controls.

## V1 delivery plan

V1 keeps the existing Rust/egui vault and its encrypted-file format. It supports API-key credentials only; password login automation and extension key capture stay out of scope until a separate isolated browser flow is proven. The first connector is GitHub issue creation, scoped to one selected repository and the GitHub API origin. It exposes no generic HTTP or raw-secret tool.

1. [x] Finish vault-backed client enrollment and grant management. Bind a grant to an authenticated client, API-key entry, GitHub repository/action, expiry and optional use count. Confirm lock, deletion, revocation and limit behavior.
2. [x] Add one broker execution path shared by adapters. It validates the exact GitHub origin, repository and action immediately before injection, blocks private destinations and redirects, injects the key only inside the connector, and returns issue number and URL only.
3. [x] Add local MCP access with a stdio adapter for the GitHub issue tool. Keep it off by default; authenticate the enrolled client through the adapter environment without putting the service key in agent configuration, command arguments, environment variables or transcripts.
4. [x] Add the owner-configured TLS remote relay with a separate bearer token and the same broker policy as local access. The relay is off until separately launched and configured.
5. [ ] Implement MCP OAuth 2.1 authorization interoperability and enroll remote clients separately instead of sharing one relay-to-vault client token. The current TLS relay uses a custom bearer token and one configured client identity, so this item is still open.
6. [ ] Verify full synthetic local and remote flows, revocation and expiry races, hostile URLs/DNS/redirects, secret-free errors/results/logs, lock behavior, supported-client setup, install/uninstall and Linux/Windows packaging. Run a focused independent security review before real credentials.

V1 is done when a local and a remote enrolled client can create an issue in its granted synthetic repository without another prompt, neither can use another credential/repository/action, revocation and expiry block the next operation, and neither client receives the API key. UI migration, generic connectors, browser credential filling and API-key capture are later work.

## Existing foundation

The current checkout has encrypted passwords, API keys and secure notes, website/provider metadata, custom fields, tags, history, backups, CSV import/export and an egui desktop interface. The extension supports exact-origin opt-in, selected login filling and reviewed password saves. API keys are excluded from browser login matching. The local broker, GitHub connector, local stdio adapter and custom TLS remote relay are implemented. MCP OAuth 2.1, separate remote-client enrollment, end-to-end remote acceptance and browser API-key capture remain planned.

Razkeep is the working name. The supported themes are Ink & Lemon, Candy Cloud, Blueprint and Type Foundry, each with dark and light appearances in the desktop and extension. Ink & Lemon is the default. The original 25 studies are preserved in `design/razkeep-concepts.html` and remain hosted. Dark stays the default and ordinary vault management stays first.

- [x] Apply the Razkeep brand to visible application, extension and documentation surfaces. Preserve vault locations, file compatibility and native-host identifiers; plan any technical rename as an explicit migration.

## 1. Credential model and data compatibility

- [x] Add an explicit API-key entry type alongside logins and secure notes. Keep secret fields encrypted and preserve the existing encryption implementation.
- [ ] Store the human-facing name, provider, account/project, website or dashboard URL, associated login websites, API base origin, notes, tags, expiry and capture source. Distinguish a website that displayed a key from an API allowed to receive it.
- [x] Give logins password controls and keys masked key controls. Keep API keys out of password generation and human-password strength scoring. Authentication connectors remain in the broker work below.
- [x] Restrict shared browser list/fill/save matching to login entries, including the existing empty legacy kind. A browser save must never overwrite an API-key entry.
- [x] Make history, search, details, editing, deletion, backup and export understand both types. Search metadata without indexing raw secret values. Agent discovery remains in the MCP work below.
- [x] Define a version/migration strategy, safe defaults and backup-before-migration behavior. Load existing vaults without losing fields. New writes use payload version 4 and retain reads of versions 1, 2 and 3. Release-tag source for v0.1.1 and v0.1.2 rejects versions 3 and 4; old binaries were not executed. Downgrade is unsupported.

Implemented metadata: name, provider, account/project, dashboard URL, API origin, source page, notes, tags and expiry. Associated login websites remain pending, so the complete metadata task above stays open. CSV preserves type, metadata and RFC 3339 expiry. A source page or API origin never grants access.

Done when: existing-vault fixtures still open, keys retain their type through save/load and CSV round trips, and login fill/save cannot select or modify a key.

## 2. Import passwords and API keys

- [ ] Build one GUI import flow with a file picker, format detection, column mapping, masked preview and explicit confirmation.
- [ ] Cover browser password CSV exports from Chrome/Brave/Edge and Firefox, then documented password-manager exports from Bitwarden, 1Password and KeePass. Confirm actual field mappings with synthetic fixtures; list the exact supported export formats.
- [ ] Add bulk API-key CSV/JSON import with mappings for provider, secret, website/dashboard, API origin, account/project and expiry. Retain a generic mapper for other exports.
- [x] Support API-key and mixed-credential CSV with the documented columns, masked review, row validation and explicit confirmation. JSON import and interactive column mapping remain open.
- [ ] Detect duplicates using credential type and relevant account/provider/origin fields. Let the person choose keep, merge or skip. Do not replace an existing secret silently.

Exact duplicate detection includes API metadata and keeps changed entries separately. Interactive merge/conflict resolution remains open.

- [ ] Preview invalid URLs, missing fields, unsupported record types and conflicts. Preserve useful existing metadata during merges and return actionable row errors.
- [ ] Save imports atomically with a recoverable backup. Imported entries have agent access disabled; imported policy fields cannot grant access.
- [ ] Keep raw import values out of logs, crash reports and temporary previews. Explain when a selected import/export file contains plaintext secrets and let the user manage that file.

Done when: a mixed import can be reviewed, corrected and committed without losing existing entries, granting agent access or silently skipping unsupported records.

## 3. Desktop GUI redesign

- [x] Implement Ink & Lemon as the lead theme, plus Candy Cloud, Blueprint and Type Foundry, with independent dark/light choices in the native app and extension. Preserve all 25 original studies, source notices and existing credential behavior.
- [ ] Carry the selected themes through future agent access and API-key capture flows when those features exist, then review the complete connected workflow.
- [ ] Build a working inventory layout with navigation, search/filterable entries and a selected-entry inspector. Use a single content view on smaller windows.
- [ ] Lead navigation with All items, Passwords, API keys and Secure notes. Keep import and ordinary account management easy to find. Place optional Agent access and its activity in a secondary area; keep counts and filters consistent.
- [ ] Show website/provider, account, type, expiry and agent-access status in useful positions. Keep secret values masked; make reveal/copy deliberate human actions.
- [ ] Make the inspector the place to edit account details, open the intended website, manage allowed destinations/actions, review history and revoke access.
- [ ] Add dedicated import review and agent-access management views. Separate the MCP service switch from per-agent item selection. Show the authenticated client, selected credentials, allowed destinations/actions, duration, optional use limits and revocation controls. An enabled server with no selections exposes no items. Routine uses within a saved grant do not open an approval page or queue.
- [ ] Cover first use, empty search, locked/disconnected vault, validation errors, missing/expired/revoked access and successful operations. Preserve entered data through recoverable errors.
- [ ] Review the six connected flow groups with synthetic data: inventory/details, editor, import review, agent access/connections, extension capture and extension fill. Inspect actual desktop screens and browser rendering, including keyboard focus, contrast and narrow layouts.

Done when: someone can import, find, edit and grant or revoke use of a credential without reading setup code or seeing an unexplained permission state.

## 4. Credential broker and permission enforcement

- [ ] Put credential use behind a trusted broker. The MCP adapter and browser bridge call this shared policy layer; neither receives vault-wide authority.
- [ ] Identify clients through their authenticated connection. Bind saved access to credentials, destination origins and allowed actions, with a human-selected expiry or until revoked and optional usage limits. Agent-supplied names and reason text are not proof of identity or authorization.
- [ ] Start with MCP off and every credential private. Let the person save explicit, visible, revocable grants through the GUI; permitted operations then run automatically without repeat prompts, including after reconnect while the grant remains valid. Stopping MCP suspends use without erasing selections. Enabling it cannot create grants. Agents cannot grant themselves access or widen their grants.
- [ ] Implement HTTPS operations covered by a saved grant, with the stored key injected inside the broker. Start with bearer/API-key header authentication; make additional authentication methods explicit connector work.
- [ ] Validate the complete destination before injection, including scheme, hostname, port, DNS results and redirect behavior. Block private/internal targets and redirects by default; any needed private service requires a separate explicit human policy. Prevent arbitrary authentication-header overrides.
- [ ] Version saved grants and check the current credential, policy, lock state, expiry, deletion, revocation, limits and request parameters before every execution. Parameters may vary within the saved scope. Reject missing or out-of-scope access with an actionable error; changing access is a deliberate human action, without blocking routine permitted use on a modal prompt. Queue limits, cancellation, timeout and reconnect behavior must fail closed.
- [ ] Return defined, connector-specific result fields. Treat raw response bodies, generated tokens, cookies and reflected credentials as sensitive. Unsupported responses return a safe error; connector/result-policy changes need explicit configuration. Redaction alone cannot establish safety.
- [ ] Keep values out of error strings, Debug output, request traces, environment variables, command arguments and persistent tool logs. Retain useful audit metadata such as client, credential ID, operation, destination, time and outcome.
- [ ] Isolate the broker from agent-readable files and processes for a meaningful protection claim. Document the limits of same-user shells, privileged software, memory access and browser page scripts.

Done when: repeated permitted operations run without human interaction and synthetic canary values reach only the allowed service. Out-of-scope, redirected, locked, expired and revoked uses never execute or return secrets.

## 5. MCP for local and remote agents

- [ ] Add an optional local MCP service controlled in the GUI, using loopback-only authenticated HTTP where a listening server is needed, plus a stdio adapter for compatible local clients. Keep both off by default, with secret-free configuration and a separate authenticated connection to the broker. Validate origins and host headers; the adapter does not hold the vault master password. The local switch never enables LAN or public access.
- [ ] Provide credential discovery limited to the current client's permitted names and metadata. Return IDs, provider/destination information, allowed operations and saved-grant status as needed.
- [ ] Define operation tools for permitted credential metadata, connector actions and operation status. Prefer named connector actions to arbitrary HTTP. Do not expose a generic browser-fill tool until its isolation and result boundary are proven. Finalize names and schemas against the selected SDK during implementation.
- [ ] Keep raw-secret retrieval, decrypted exports, arbitrary shell execution and agent-controlled approval outside the agent API. Exclude free-form notes and secret custom fields from metadata responses.
- [x] Add an owner-configured TLS remote relay using a separate bearer token and the same broker policy. Remote client enrollment and MCP OAuth 2.1 remain pending.
- [ ] Add GUI enrollment, connection identity, scopes, expiry, disconnect and revocation. Store remote client authentication in its trusted runtime, outside the model context. Keep the remote listener disabled until the person configures it.
- [ ] Use the same broker policy for local and remote calls. Implement agent sign-in only through a trusted isolated browser connector that prevents agent scripts, snapshots and tool results from reading filled secrets. An ordinary agent-controlled DOM cannot satisfy this boundary. Return permitted action results without handing over passwords, cookies or transferable login sessions.
- [ ] Prove compatibility with real MCP clients: a local coding agent and an agent running on a separate machine. Document transport support and precise setup steps for each tested client.

Done when: after one human grant, both clients can discover permitted metadata, run multiple allowed operations and receive appropriate results without another approval. Revocation or expiry stops later use; neither client can retrieve the credential value.

## 6. Extension capture and filling

- [ ] Preserve reviewed password saving after a user submits a login, including add/update choices and the exact website/account shown in the desktop confirmation.
- [ ] Add conservative API-key detection using field labels, names, autocomplete hints and known provider patterns. Offer an explicit Save this field action when detection is uncertain or a provider displays a generated key outside a normal form.
- [ ] Require deliberate capture and review. Do not collect general keystrokes, scan whole pages by default or save hidden/password-like fields indiscriminately. Treat OTPs, recovery codes and payment fields separately.
- [ ] Capture useful source context: site origin, page title and a reviewed provider/account suggestion. Never treat the capture site as an automatic API destination grant.
- [ ] Support selected credential fill into a verified target field. Password fill and API-key fill have distinct selection and matching rules, with no automatic form submission.
- [ ] Check the active tab, current origin, frame origin and field again at capture/fill time. Handle navigation, replaced forms and stale selection; require separate permission for a cross-origin frame.
- [ ] Use narrow site permissions and short-lived staging. Clear pending values on expiry, lock, disconnect, tab closure or rejection where the browser lifecycle permits. Keep secret values out of extension persistence, console output and agent-visible snapshots.
- [ ] Redesign the popup with the chosen Razkeep design: current website, connection state, matching logins/keys, reviewed capture and a clear link to the full vault. Cover locked, denied, offline, no-match and save-success states.

Done when: login and key capture/fill work on synthetic ordinary and dynamic forms, mismatched origins are refused and the user can recover when automatic field detection fails.

## 7. Verification and open-source delivery

- [ ] Add focused regression coverage for entry kinds, imports, compatibility and browser matching. Keep fixtures synthetic.
- [ ] Test the default-off service, empty permissions after enabling, GitHub allowed while Google stays private, persisted selections across service toggles and repeated authorized uses without prompts. Cover client/credential isolation, out-of-scope request mutation, expiry/revocation races, lock/unlock, hostile destinations/redirects and secret-bearing service responses. Check transcripts, logs and errors with canary credentials; record the exact tested boundary.
- [ ] Exercise desktop and extension workflows in real windows with keyboard and accessibility checks. Preserve screenshots and outcomes from the actual revision; source checks are not visual acceptance.
- [ ] Run formatting, Clippy, Rust tests, extension tests and packaging gates appropriate to the change. Include the new MCP/bridge runtime and required extension assets in install/uninstall and release checks.
- [ ] Update the existing README, extension setup instructions and security documentation with import formats, MCP setup, permissions, recovery, revocation and known limits. Include a synthetic walkthrough for contributors.
- [ ] Verify licenses and retained notices for reused design assets and dependencies, document security reporting and complete a focused independent security review before calling the feature ready for real credentials.

Done when: a clean installation passes the local and remote walkthroughs, lock and revoke stop new use immediately, existing vault workflows still work and the published documentation matches the shipped package.

## Build order

1. Specify the model and broker boundary, then implement entry-kind isolation and data compatibility.
2. Build the import flow and desktop inventory/editor together using the established design.
3. Implement the broker and local MCP adapter with saved access grants, prompt-free repeated-use checks and negative tests.
4. Extend capture/fill and the extension popup using the shared policy.
5. Complete authenticated remote MCP, enrollment and remote-browser request handling.
6. Verify the connected local/remote workflows, packaging and open-source documentation.

The full requested release includes every workstream above. Work on remote access follows the local policy implementation so both routes enforce the same controls. The user mentioned unlimited apps in version 2; clarify whether that means more connected clients or a different app experience. It does not imply granting access to every vault item.

## Safety limits to explain in the product

The legitimate website or API receives the credential when authenticating. The product goal is to keep it out of model inputs, transcripts and unrelated destinations. A fully privileged agent or compromised broker host can defeat process/file isolation. Website scripts can read values filled into their own forms. Service responses may carry new secrets. These limits must remain visible in the design and documentation; no absolute leak-proof claim is supported.

## Planning evidence

Prepared against source revision `d687eb9` and the connected Eidova 0.2.0 tools on December 30, 2026. Inspected `src/vault.rs`, `src/browser.rs`, the desktop entry UI, the extension, `DESIGN.md` and current test/release gates. Eidova brief and direction guidance were retrieved; no new interface was rendered or approved in this planning pass. The API-key browser-matching, CSV-kind and password-scoring gaps are source findings. Three exploratory tests from the earlier implementation attempt were removed from this planning diff; their earlier run has no recovered final result.
