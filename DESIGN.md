# tgsBoom desktop design

> Shared interface values for the Windows Tkinter/ttk application. Read this file before UI work.

Updated: 2026-12-05

## Direction

- **Style:** better-design house style, premium ultra-minimal; black, near-white, restrained, and content-led.
- **Concept:** a precise video editing bench for turning Telegram TGS packs into production media.
- **Qualities:** measured, legible, exact.
- **Avoid:** promotional panels, decorative glow, gradients, icon cards, arbitrary spacing, and animated status decoration.
- **Composition:** source and destination controls share a two-keyline form on the left; operation status, a transport-like progress rule, and a timecoded log form the right channel.
- **Signature detail:** the log uses `HH:MM:SS` timecodes and the 8 px progress rule reads like a compact editing transport.
- **Motion:** immediate, native, and functional. There is no idle motion. The native-motion exception below replaces web-oriented press/spring choreography.

## Code tokens and units

Canonical values are the constants and named `tkinter.font.Font` / `ttk.Style` definitions in `tgsboom/gui.py`.

Tk font sizes are points; spacing and control dimensions are logical pixels at the active Windows DPI. The application does not disable system DPI scaling.

## Typography

| Role | Tk token | Family | Size | Weight | Usage |
| --- | --- | --- | --- | --- | --- |
| title | `title_font` | Geologica | 24 pt | 500 target; native normal | Product name |
| section | `section_font` | Geologica | 14 pt | 500 target; native normal | Form and status headings |
| body | `body_font` | Geologica | 11 pt | 340–400 target; native normal | Fields, buttons, primary status |
| small | `small_font` | Geologica | 10 pt | 400; native normal | Labels and secondary copy |
| caption/log | `caption_font` | Geologica | 9 pt | 400; native normal | Hints and timecoded log |

- Bundle and privately register `resource_path("Geologica.ttf")` with `AddFontResourceExW(..., FR_PRIVATE, ...)` before creating named fonts. Remove it with `RemoveFontResourceExW` on teardown when registration succeeded.
- Geologica has full Cyrillic coverage. Fallback: `Segoe UI`, then Tk's default sans font.
- Tk 8.6/Windows GDI does not expose the variable 340/500 weights reliably. Use its native normal instance rather than synthetic bold; size and spacing carry hierarchy. System dialogs and pickers use Windows fonts.

## Color

| Role | Token | Value | Usage |
| --- | --- | --- | --- |
| canvas | `CANVAS` | `#000000` | Window and log background |
| surface | `SURFACE` | `#161617` | Grouped form and status region |
| surface-raised | `SURFACE_RAISED` | `#1d1d1f` | Fields, secondary actions, progress trough |
| surface-hover | `SURFACE_HOVER` | `#2c2c2e` | Hover/pressed secondary controls, hairlines |
| text | `TEXT` | `#f5f5f7` | Primary text and progress fill |
| text-secondary | `TEXT_SECONDARY` | `#a1a1a6` | Labels, hints, timecodes |
| text-disabled | `TEXT_DISABLED` | `#6e6e73` | Disabled control labels |
| field-border | `FIELD_BORDER` | `#86868b` | Input boundaries |
| action | `ACTION` | `#f5f5f7` | Start button fill |
| action-hover | `ACTION_HOVER` | `#ffffff` | Start hover fill |
| action-pressed | `ACTION_PRESSED` | `#d9d9de` | Start pressed fill |
| on-action | `ON_ACTION` | `#000000` | Start label and selected log text |
| focus/selection | `FOCUS` | `#2997ff` | Focus outline and selection only |
| danger | `DANGER` | `#ff453a` | Error text, always with wording |
| success | `SUCCESS` | `#30d158` | Completion text, always with wording |

Normal text uses `TEXT` or `TEXT_SECONDARY` on `CANVAS`, `SURFACE`, or `SURFACE_RAISED`. The primary action uses `ON_ACTION` on `ACTION`. These house-style pairs exceed 4.5:1; field boundaries exceed 3:1. State is never conveyed by color alone.

## Spacing and exact grid

Scale: **0, 4, 8, 12, 16, 20, 24, 32 px**.

- Window content padding: 32 px horizontally and 24 px vertically.
- Header to workspace and workspace to action row: 20 px; action row to dependency notes: 12 px.
- Workspace columns: flexible 11:7 ratio with a 24 px gutter. Both channels share top and bottom edges.
- Group padding: 20 px. Form label column: 104 px; label-to-control gutter: 12 px.
- Form rows: 12 px between peer rows; label-to-control optical relationship is handled by centered grid rows, not manual offsets.
- Within grouped controls: 4 or 8 px. Button peers: 12 px. All siblings use grid/pack container padding, never placed coordinates.
- The output entry and picker share one row; all action buttons share one baseline and nominal height.

## Dimensions and resizing

- Default window: **960 × 760** logical px, clamped to available screen space.
- Minimum window: **760 × 650** logical px.
- Form controls and buttons: nominal **40 px** high; ttk vertical padding is 8–10 px according to role.
- Progress rule: **8 px** thick.
- Log: flexible height, six rows minimum, vertical scrollbar, word wrap, read-only, keyboard focusable and copyable.
- The form remains fixed to its two keylines. Status and dependency text wrap to their container; output paths scroll inside their entry; the log and status region absorb extra height.

## Components and native Windows exceptions

- Fields use `SURFACE_RAISED`, a 1 px `FIELD_BORDER`, and a 2 px `FOCUS` indication where supported by the ttk layout.
- The single primary action has an `ACTION` fill. Cancel, browse, and open-output are secondary tonal actions. Disabled controls remain visible and report their state through availability and wording.
- The token entry uses native masking. Format selection is a read-only combobox. Checkboxes, combo popups, scrollbars, pickers, and messageboxes preserve familiar Windows keyboard/pointer behavior.
- **Native shape exception:** ttk/Windows controls remain rectangular with platform metrics. Web pill and 12 px field radii are not imitated with custom canvas widgets. Native file dialogs and alerts remain system-rendered.
- Tab order follows the task: token, save-token, pack, output, picker, format, overwrite, start, cancel, open-output, log. F5 starts, Escape requests cancellation during a run, and Ctrl+O opens the output location. All controls have persistent visible labels or unambiguous button text.

## Native-motion exception

| Rule | Scope | Reason | Source |
| --- | --- | --- | --- |
| No scripted spring, bloom, scale, progress interpolation, or window animation | Entire Tkinter/ttk application | Native controls already provide immediate press/check/selection feedback; truthful worker progress must not lag or overshoot. Tk canvas imitation would reduce keyboard and DPI fidelity. | Windows desktop platform adaptation and user-requested native-motion exception, 2026-12-05 |
| Instant status and log updates | Worker progress and completion events | These are measured operation values, not decorative transitions. Updates are marshalled to Tk through its event queue. | Desktop task behavior |
| Windows animation preference remains untouched | Application lifetime | Do not duplicate or override OS window animations. No idle animation or reduced-motion-only content is introduced. | Windows platform convention |

## Copy, privacy, and feedback

- Interface language: Russian. Labels are short and specific; hints only state real prerequisites, formats, storage consequences, or recovery steps.
- Dependency notes are static text, not inactive buttons: video formats require FFmpeg in `PATH`; PNG does not; rendering requires Playwright Chromium and the displayed install command.
- The token is masked and is never written to the log, status, or dialogs. All exception text passes through secret redaction before display.
- The log is read-only and timecoded. Errors preserve inputs and explain the next action. Cancellation and close-during-run states use explicit wording.
- No fake completion, placeholder output, decorative badges, page narration, or helper text that merely repeats a label.

## Prohibited patterns

`slop:marketing-in-tool`, `slop:identical-card-grid`, `slop:icon-tile`, `slop:cardocalypse`, `slop:ai-palette`, `slop:lazy-cool`, `slop:background-glow`, `slop:default-font`, `slop:flat-hierarchy`, `slop:page-narration`, `slop:label-paraphrase`, `slop:helper-text-by-default`, `slop:dead-controls`, `slop:pulsing-status-dot`, and `slop:scroll-reveal-all`.
