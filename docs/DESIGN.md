# khoai-bar Design System

This document defines the visual language, motion architecture, and layout rules for `khoai-bar` (Rust + `eframe`/`egui` + `x11rb` on Ubuntu X11). Read this before implementing or modifying any island, popup, or theme code.

## 1. Core Principles

1. **One viewport per monitor, click-through by mask.** Keep the X11 viewport size stable before the first frame of an expansion and until after the last frame of collapse. Use the X11 `Shape` input mask to keep transparent space click-through. Do not resize the window mid-animation.
2. **One task per card.** An expanded island only shows controls and data belonging to that island. Do not duplicate media controls inside the Clock/Date-Time card.
3. **Calm at rest, responsive on interaction.** Avoid visual noise, heavy borders, and jarring hover flashes. Use subtle elevation and opacity shifts to communicate state.
4. **Fixed taskbar baseline.** Expanding any card must never shift, stretch, or distort the collapsed taskbar row. All collapsed pills stay anchored to `y = viewport_height - bottom_margin - bar_height`.
5. **No emojis or decorative icons in code comments or terminal logs.**

## 2. Color Palette & Elevation (60-30-10)

Centralize all colors in `src/theme/` instead of hard-coding RGB values in UI code.

* **60% Neutral Surfaces:**
  * Base island fill (`surface_base`): dark slate/graphite with high opacity (`alpha: 0.88–0.94`) so desktop text behind VS Code or terminals never bleeds through.
  * Elevated inner surface (`surface_elevated`): slightly lighter neutral tint (`+0.05` white overlay) for nested controls, buttons, or unfocused running app highlights.
* **30% Foreground Content:**
  * Primary text/icon (`text_primary`): soft off-white (e.g., `#cdd6f4` / high contrast without harsh pure `#ffffff`).
  * Secondary/muted text (`text_muted`): `text_primary` at `~0.55` alpha for weekday headers, labels, and inactive icons.
  * Rim border (`border_rim`): `1.0px` white at `0.08–0.12` alpha.
* **10% Accent (`accent_color`):**
  * Reserved strictly for active/focused states, today's calendar date, and primary toggle confirmations.
* **Hover & Press Feedback:**
  * Keep the base dark translucent fill intact.
  * Hover tint: very subtle white overlay at `0.06–0.08` alpha (never wash out the pill).
  * Press tint: `0.10–0.12` alpha.

## 3. Spacing & Typography

* **4px / 8px Spacing Grid:** Use multiples of `4.0` (`4, 8, 12, 16, 20, 24`) for all margins, padding, and gaps.
  * Related elements inside a group: `4–8px`.
  * Separation between distinct groups: `12–16px`.
  * Uniform inner padding on all four sides of expanded cards (`16px` standard).
* **Typography Hierarchy:**
  * Hero figures (live clock in Date/Time card): `28–32px`, `text_primary`.
  * Section/card headers & active values: `14–16px`, `text_primary`.
  * Body & buttons: `13px`, `text_primary`.
  * Micro-labels & weekday headers (`M T W T F S S`): `11px`, `text_muted`.
* **Tabular / Fixed-Width Numbers:** Reserve fixed horizontal width for dynamic numbers (e.g., 3-digit max width for CPU percentage, tabular alignment for clocks and timers) so neighboring elements never jitter.
* **Vietnamese Support:** Always load a system TTF with full Vietnamese/Latin Extended coverage (e.g., `DejaVuSans`, `NotoSans`, or `Ubuntu`) at the front of `FontFamily::Proportional` and fallback for `Monospace`.

## 4. Layout Structure (Bottom Bar)

The bottom bar reserves symmetrical vertical breathing room (`strut_height = bar_height + 2.0 * bottom_margin`) so maximized windows never touch the top edge of the pills.

* **Left Cluster:** Media pill (MPRIS) + standalone CPU/RAM pill (3-digit fixed CPU% + sparkline, RAM ring + %).
* **Center Cluster (App Dock):**
  * Horizontally centered strictly at `monitor_width / 2.0`, independent of left/right cluster widths.
  * Maximum `6` pinned apps (`max_pinned = 6`) by default.
  * Square app icons are alpha-clipped to rounded corners (no white corner fills).
  * Running indicator underline is a `painter` overlay anchored near the bottom edge of the pill. It does NOT participate in layout or push icons upward.
  * Vertical separator line sits at the exact midpoint between the last pinned app and the first unpinned running app.
  * All icons and the 2x2 App Grid button sit at the exact vertical midpoint of `bar_height`.
* **Right Cluster:** Compact desktop status (Battery, Wi-Fi, Bluetooth, Volume) + Clock pill (date next to time) + circular Hide/Pin button (`width == height == bar_height`, `corner_radius = bar_height / 2.0`).
* **Defaults:** `launcher`, `khoai_fish`, and the circular `settings` button remain disabled by default. Visibility mode defaults to `manual`.

## 5. Morphing & Motion (Smooth-Inspired)

* **5-Value Shared Geometry:** Drive every expanding island from a single spring-animated state:
  `(x, y, width, height, corner_radius)`
  Bind the background fill, rim border, and inner `clip_rect` directly to these 5 values so layers never drift apart or flicker.
* **Damped Spring Interruptibility:** Track both position and velocity. If the user toggles a card mid-animation, reverse smoothly from the current position and velocity instead of jumping.
* **Directional Horizontal Expansion:**
  * Right-side islands (Clock, Status): anchor the **right edge**, expand **leftward**, and slide neighboring islands to the left outward.
  * Left-side islands (Media, CPU/RAM): anchor the **left edge**, expand **rightward**, and slide neighboring islands to the right outward.
* **Content-Fitted Bounds:**
  * Calculate expanded card width from the widest inner element (e.g., full 7-column calendar grid + horizontal padding), clamped within safe bounds (`min_width` / `max_width`) so long media titles truncate with ellipsis instead of stretching across the monitor.
  * Calculate expanded card height dynamically from actual content height + uniform padding. Eliminate dead empty voids at the bottom.
* **Clean Replacement & Dismissal:**
  * When an island expands, replace its collapsed content completely rather than drawing behind the card.
  * Do not draw a visible `"Close"` button inside expanded cards. Clicking the empty bottom area, pressing `Escape`, or clicking outside (left/right click anywhere outside the card rect without swallowing the external click) collapses the card back into its pill.
* **Draw Order:** Always paint the card background fill first, then the clipped inner content at full opacity (`1.0`) when settled, then the rim border.

## 6. Card Content Specification

* **Clock / Date-Time Card:** Live large clock, muted full date, monthly calendar grid with `<` / `>` month navigation and rounded `accent_color` today marker, plus compact single-row focus timer controls. No media controls.
* **Media Card (Planned):** Track title/artist (truncated cleanly), seek/progress bar if available, Previous / Play-Pause / Next controls.
* **CPU/RAM Card (Planned):** Detailed RAM usage (`used / total GB`), expanded CPU history sparkline, top processes summary.
* **Status / Quick Settings Card (Planned):** Wi-Fi toggle/network info, Bluetooth toggle, volume slider + mute toggle, battery status.