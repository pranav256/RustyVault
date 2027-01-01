# Razkeep

Razkeep is the approved product name. The primary product is a personal laptop
vault for passwords, API keys and their websites. MCP is an optional integration
and starts off. The vault and browser extension work without MCP.

On December 30, 2026, the user rejected Raycast, then rejected the colors and
unintuitive composition of the Workbench, Cabinet and Ledger comparison. Those
directions are superseded. The user selected Ink & Lemon as the lead direction,
with Candy Cloud, Blueprint and Type Foundry as additional themes.
Dark remains the default; every theme includes a light appearance.

The blue-gray replacement was also rejected as dull. The current study in
`docs/razkeep-concepts.html` preserves twenty directions informed by Eidova
Brutalism and adds five distinct alternatives: Aurora Glass, Folio, Candy Cloud,
Signal Desk and Ember Safe. A standalone copy of all 25 is saved in
`design/razkeep-concepts.html`. Preserve this original archive. Compare
different compositions and materials on the same vault, agent-access and
extension tasks. The gallery and shortlist belong to the study only. Dark
remains the primary product target. The study uses original HTML/CSS, system fonts
and synthetic data, with no live credential operations.

Use Eidova for composition, materials, controls and interaction guidance. Review
the actual states at desktop and narrow widths. The requested theme selector
belongs in Appearance settings; the full 25-concept gallery stays separate. Palette changes alone do not
resolve an overall design rejection. Mockups must identify planned features.

Turning on MCP starts local access only; it grants no credential access. The
owner selects individual items for each authenticated agent. Make the difference
concrete: GitHub can be allowed while Google stays private. Separate the service
switch from item permissions. Turning it off stops agent use and keeps saved
selections; turning it on restores only existing valid grants. Imports and new
captures always start private. Remote access requires separate enrollment and
an explicitly configured authenticated route, with no public or LAN listener
enabled by the local switch.

The person grants an authenticated agent access to chosen credentials,
destinations and actions. That saved permission covers repeated matching uses
without asking again, until the person revokes it or its chosen duration ends.
Show active access and revocation in the GUI. Missing, expired or out-of-scope
permission stops the operation; the agent cannot widen its own access. Do not
add a per-operation approval page or queue to the normal workflow.

Agent tools expose permitted actions and safe metadata. A trusted broker applies
the credential to its approved destination and returns a defined result. Do not
add raw-secret retrieval or describe MCP as broadcasting passwords. Masking a
field does not isolate it from an agent with browser DOM or process access.
Agent sign-in needs a trusted isolated browser connector; passwords, cookies and
transferable sessions must not be handed back through the agent tools. Planned
controls do not establish an absolute leak-proof guarantee on a compromised host.

The user mentioned unlimited apps in version 2. Its meaning is unresolved. More
connected clients must not imply access to every credential.

Keep existing vault paths, formats and native-host identifiers compatible. The
approved rebrand names the executables `razkeep`, `razkeep-bridge`, `razkeep-agent`
and `razkeep-remote`; existing installations rerun browser setup after updating.
Track any later storage migration explicitly. Name and design exploration does not establish
brand clearance, implemented security controls or user acceptance.

The approved artwork is the owner-supplied interlocked RK mark, retained verbatim
in `assets/razkeep.svg` and `assets/razkeep_short.svg`. Use the authored light and
dark variants without theme tinting or stretching. The former coral key icon and
the later comparison alternatives are not the selected logo.

## Source and native mapping

The runtime adapts the selected original concepts from the saved gallery.
The earlier Eidova/OpenDesign Raycast source remains archived in
`assets/themes/raycast/`. Its original tokens and design notes retain Apache-2.0 attribution
in `assets/themes/LICENSE.txt` and `assets/NOTICE.md`. Other kits remain
archived reference assets from the earlier comparison.

Ink & Lemon uses cream paper in light mode and ink-colored surfaces in dark
mode, with lemon actions, outlined cards and hard offset shadows. Candy Cloud
uses violet and pink, rounded controls and a collection shelf above the inspector.
Blueprint uses
square fine outlines, a drawing grid and monospace type. Type Foundry uses
oxblood or warm coral accents, a large masthead and ruled inventory rows.
Roles are mapped in `src/appearance.rs`; small text and control borders are
adjusted for contrast. The extension uses matching roles in `popup.css`.

Use bundled Inter for UI and display text and the existing monospace face for
Blueprint, secrets and codes. Geometry and shadows follow each theme. Preserve the
native widgets, 4px spacing scale, 12px horizontal / 8px vertical text-input
padding, scrolling and keyboard behavior. Navigation is 192px wide, with 36px
rows and aligned native counts. Credential values share a single quiet surface
with aligned trailing copy actions. Settings use grouped sections with 16px
insets; timing preferences remain bounded native inputs.

The selected theme and dark/light mode are stored outside the vault in
`appearance.txt` as JSON. Existing plain `dark` and `light` preferences still
load; missing or invalid preferences use dark Ink & Lemon. Retired Arcade Cabinet
preferences load Ink & Lemon while keeping their saved mode. Demo changes stay in
memory. The extension stores only its theme and mode alongside its existing
site permissions, separately from the desktop preference. Vault contents and
browser credential behavior are independent of appearance.

The optional OTP feature generates a website's two-step sign-in codes.
It does not change vault unlock. Keep existing OTP secrets and code generation;
the detail label identifies these as website verification codes.

## Verification

See `docs/ui-polish-review.md` for the current visual review and
`docs/theme-browser-review.md` for the historical comparison evidence.
Source checks and contrast tests do not establish complete visual or
accessibility approval.

## Guidance attribution

Polish guidance adapted from Unslop by Damir Sokolovsky
([@heydamir](https://x.com/heydamir), [source](https://heydamir.design/unslop)),
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The earlier Eidova/OpenDesign Raycast kit remains an archived reference.
The selected themes use Eidova product, UI and UX guidance. Preserve
notices for any materials copied into a deliverable.
