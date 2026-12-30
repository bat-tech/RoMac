---
name: romac-desktop-ui
description: Design rules and visual QA workflow for RoMac's native Rust egui desktop UI on macOS and Windows. Apply whenever editing screens, toolbars, tables, cards, modals, or theme tokens in src/ui/.
---

# RoMac Desktop UI Rules

RoMac is a compact, utilitarian multi-account desktop manager built in Rust (`egui`/`eframe`). Every screen should feel crisp, calm, properly centered, and immediately scannable on both macOS and Windows — never loud, cramped, or generic.

## 1. Visual Hierarchy & Action Restraint

- **One primary CTA per view or bar:** Only one solid accent button leads a region (`Browser Login` in the top toolbar, `Launch Selected` / `Open Roblox` in the bottom launch bar, `Save` in a modal).
- **Repeated row actions stay quiet:** Per-row primary triggers (`Launch`, `Join`) use `tinted_accent_button` rather than stacked solid-blue rectangles so rows do not shout at the user.
- **Destructive & secondary action discipline:**
  - Row edit/utility buttons (`Edit`, `Pin`, `Use`, `Copy`, `Select All`, `Clear`, `Validate`) use `ghost_button` (borderless resting, subtle hover surface).
  - Row delete buttons (`Del`) use `ghost_danger_button` (muted resting, tinted red on hover).
  - `Kill` and `Kill All` use `danger_button` only when instances are actively running (otherwise muted disabled styling).
- **Support button stays understated:** `Donate` uses a warm, low-contrast tint in the toolbar and settings card — never competing with `Browser Login`.

## 2. Status Signals (No Pill Soup)

- Reserve rounded `status_pill` badges strictly for **live or actionable states**:
  - Active running count (`2 running`) and running process tags (`PID 48210`).
  - Session warnings (`Expired`, `24d old`).
  - Server capacity alerts and friend indicators.
- Healthy/baseline metadata stays quiet:
  - Healthy `Valid` sessions render as `inline_status_dot_label` (tiny green dot + muted text, no box/border).
  - `Group` renders as understated muted text or subtle borderless tag so alerts pop immediately.
  - Neutral `0 running` in the top bar uses muted text without green glow.

## 3. Palette, Surfaces & Typography

- Use semantic tokens from `ThemeColors` (`src/ui/theme.rs`) exclusively — never hardcode arbitrary RGB values inside feature views.
- Keep surface separation crisp with 1px hairline borders (`t.border`), subtle alternating row stripes (`t.stripe`), and consistent corner radii:
  - Controls / inputs / buttons: `6px`
  - Segmented tracks / small rows: `7–8px`
  - Cards / table containers / modals: `10px`
- Keep control heights aligned to a single horizontal centerline (`28px` standard buttons/inputs/combos, `24px` segmented tab buttons, `20px` status pills).
- Format large numeric counts with thousands separators (`412,500`).

## 4. Layout & Minimum Window Width (`840×520`)

- **Top toolbar (`54px`):** Mathematical 3-zone layout with the segmented control (`Accounts` | `Games` | `Settings`) centered on the exact window midpoint. Keep left and right zones compact so neither collides with the center tabs at `840px` width.
- **No cramped single-line toolbars:** On `Accounts`, split the header into two balanced strips that each fit comfortably inside `808px` inner width:
  1. **Menu / Action strip:** Title + account/selection count on the left; **`Refresh Status`**, `Validate`, `Auto-Relaunch`, `Kill (N)`, and `Kill All (N)` on the right.
  2. **Filter / Selection strip:** `Search accounts...`, `Group`, `Sort`, `Asc`/`Desc` on the left; `Select All` and `Clear` on the right.
- **Table framing:** Wrap data tables (`Accounts`, `Games → Servers`) inside `table_container_frame(t)` with subtle header dividers and generous row height (`52px` accounts, `40–44px` servers).
- **Context-aware bottom bar:** Show the full Launch Bar on `Accounts` and `Games`; on `Settings`, swap it for a slim `30px` footer status/toast bar so launch inputs never clutter configuration panels.

## 5. Verification Checklist

1. `DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo check` and `cargo test` pass with **0 warnings**.
2. `DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo check --features demo-capture` passes with **0 warnings**.
3. Capture screenshots with `--features demo-capture` for `accounts`, `games`, and `settings` using demo-only data — **never** real cookies, usernames, user IDs, or personal paths.
4. Visually inspect every captured PNG to verify:
   - Center alignment of the top segmented control and empty/modal states.
   - Zero overlapping, clipped, or crowded controls.
   - Strong dark-mode contrast and readability.
   - Alerts (`Expired`, `Nd old`, `PID`) stand out clearly against quiet baseline metadata.
5. Keep Windows `#[cfg(target_os = "windows")]` and macOS `#[cfg(target_os = "macos")]` branches clean and warning-free.
