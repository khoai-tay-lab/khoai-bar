# khoai-bar Design System

Extracted from local `fursonek/smooth` at commit
`0b93af734ee2cc3ff02f89d10e24eb874bd22107`. The source tokens below are exact;
Ubuntu adaptations are identified separately. Coordinates are logical pixels
(egui points), multiplied by `pixels_per_point` for X11 rectangles. No Direct2D,
DirectWrite, Win32, dwmapi, WARP, or Windows Composition dependency is imported.
Portable math and palette formulas are adapted under Smooth's MIT license;
see [SMOOTH-LICENSE-MIT](SMOOTH-LICENSE-MIT).

## Source map

| Smooth source | Extracted behavior |
| --- | --- |
| `crates/shapes/src/color.rs` | `Palette::new`, HSL tints, straight alpha, accent contrast |
| `crates/shapes/src/geom.rs` | Rect edges, inset, center, columns and mirroring |
| `crates/motion/src/lib.rs` | Analytical spring position/velocity, interruption, motion tokens |
| `crates/compose/src/glass.rs` | Five scalar geometry channels, tint/rim gradients, shadow, press scale |
| `crates/compose/src/parts.rs` | Frame inset/radius, spring glide/squeeze, shared geometry binding |
| `crates/compose/src/painter.rs` | Text/display font selection, tabular figures, clipping, rounded painting |
| `crates/shell/src/views/bar.rs` | 40/46-point bar proportions, 42-point slots, measured text, fine gaps |
| `crates/shell/src/views/quick.rs` | 384-point popups, 16-point insets, tile/control spacing |
| `crates/shell/src/ui.rs`, `views/mod.rs`, `crates/core/src/config.rs` | Actual button sizes, radius policy, default tint and screen distance |

`parts.rs` provides animated primitives; button styling lives in `shell/src/ui.rs`.
`geom.rs` contains rectangle helpers, while corner clamping lives in the painter
and glass bindings. The painter accepts explicit text sizes rather than imposing
a universal type scale. Do not attribute inferred design rules to those files.

## Exact dark palette

Let `h` be the accent's HSL hue in degrees and `s = clamp(strength, 0.3, 0.95)`.
Alpha replaces opacity, rather than multiplying RGB. Quantize to bytes with
`round(clamp(channel, 0, 1) * 255)`; egui then stores premultiplied colors.

| Token | Exact source value | Rounded alpha byte |
| --- | --- | --- |
| `text` | `#f6f6f8` | 255 |
| `dim` | white, alpha `0.66` | 168 |
| `faint` | white, alpha `0.48` | 122 |
| `card`, `well`, `glow` | white, alpha `0.065` | 17 |
| `track` | white, alpha `0.12` | 31 |
| `raised` | white, alpha `0.17` | 43 |
| `line` | white, alpha `0.09` | 23 |
| Tint top | `HSL(h, 0.16, 0.075)`, alpha `s` | variable |
| Tint bottom | `HSL(h, 0.20, 0.055)`, alpha `min(s + 0.08, 0.97)` | variable |
| Solid fallback | `HSL(h, 0.10, 0.09)`, opaque | 255 |
| Rim top | white, alpha `0.16` | 41 |
| Rim bottom | white, alpha `0.048` | 12 |
| `good` | `#4ade80` | 255 |
| `warn` | `#fbbf24` | 255 |
| `bad` | `#f87171` | 255 |
| `accent` | supplied accent, not a fixed palette swatch | 255 |
| `on_accent` | whichever of `#101014` and white has greater WCAG contrast against accent | 255 |

Smooth's default tint strength is `0.62` (top alpha 158, bottom alpha 179).
Its initial accent is `#7aa2f7`, subsequently supplied by appearance/wallpaper.
Wallpaper accent extraction uses 36 hue buckets, weights
`saturation * (1 - abs(2 * lightness - 1))^0.7`, skips weights below `0.06`,
and scores neighbors at `0.6`. `vivid` clamps saturation to `0.55..0.85` and
lightness to `0.58..0.68`; `readable` mixes 8% white up to 16 times until contrast
against `#131318` reaches 5.0. This port retains the configured accent rather
than introducing wallpaper sampling.

`src/theme/palette.rs` is the UI palette authority. The existing Dark Glass
background/text defaults resolve to the hue-derived tint and `#f6f6f8`.
Existing custom background/text colors and light/custom presets remain usable.
The saved schema and appearance controls are unchanged. This Ubuntu adaptation
retains configured `bg_alpha` (default `0.78`) and raises only the expanded card
toward at least `0.90`, for legibility without compositor blur. Default border
opacity `0.09` selects Smooth's exact rim pair; custom opacity scales both stops
relative to that default. Configured border width remains effective.

## Glass and elevation

Source draw order: shadow, clipped backdrop, vertical tint, refresh veil,
content, rim, then above-glass overlays. Backdrop modes are live blur, blurred
wallpaper, and solid fallback. Source live saturation is `1.55` for dark and
`1.35` for light. Its refresh veil is white alpha `1/255`, fading over 1500 ms.
These Windows compositor effects are not emulated by capturing desktop pixels.

Ubuntu paints translucent tint over the X11 composited desktop; there is no
live backdrop blur. Nested cards use `card/well`, inactive controls use `track`,
focused running-app backgrounds use `raised`, and hover uses `glow`. The rim is
a vertical gradient with a default one-point stroke inside the shape. Smooth's
stroke geometry is inset `0.5`, sized `(w - 1, h - 1)`, radius `max(r - 0.5, 0)`.
The egui renderer recolors rounded tessellated meshes while preserving edge
antialiasing. It paints the dashboard rim after the content.

Source shadow: reach `round(34 * scale)`, reference corner
`round(22 * scale * corner_fraction)`, drop `round(reach * 0.18)` along the shadow
direction. For signed distance `d`, opacity is
`strength * (0.62 * (1 - clamp(d/reach + 0.12, 0, 1))^3 +
0.30 * (1 - clamp(d/(reach*0.22), 0, 1))^2)`, clamped to 0..1.
Default dark strength is 1; light strength is 0.55. The egui adaptation uses
34-point soft and 7-point contact blurs at those 0.62/0.30 weights, offset down
6 points. This is an approximation of the source falloff, not a pixel-identical
nine-grid texture. Shadows never enter the X11 input shape.

## Geometry, spacing, and type

Smooth rectangle inset subtracts twice each inset, clamping dimensions to zero.
Equal columns use `(width - gap * (count - 1)) / count`. Rounded fills clamp
radius to `min(radius, width/2, height/2)`; outlines subtract half the stroke
width from both bounds and radius. Hit containment includes left/top and excludes
right/bottom. egui's rounded rectangle radius is quantized to integer points.

| Source proportion | Exact value |
| --- | --- |
| Ordinary island height / dynamic pill height / toast pill | 40 / 46 / 62 |
| App slot / default icon | 42 / 26 |
| Default screen-edge distance | 8 |
| Island radius | `min(min(w,h)/2, 24) * corners/100` |
| Calendar/widget radius / generic panel radius | 24 / 28 |
| Menu radius / tooltip radius / carried item radius | 18 / 11 / 15 |
| Quick panel width / inset | 384 / 16 |
| Wide tiles | 2 columns, 62 high, 8 gap, 17 radius |
| Small tiles | 4 columns, 66 high, 8 gap, 15 radius |
| Tile group height | `rows * (height + 8) + 4`, or zero when empty |
| Quick header | 36 high then 12 gap; 32 back button then 8 gap |
| Quick slider allocation | 38 high then 10 gap |
| Tray cells / icon / hit square | 42 / 16 / 38 |
| Button radius / horizontal text inset | `min(height/2, 14)` / 8 |
| Icon button glyph / radius | 15 / half button height |
| Status outside gap / chunk side inset / inner top-bottom inset | 6 / 9 / 4 |
| Clock date-to-time gap | 7 |
| Typical app outer inset / media button | 5 / 30 |

Smooth uses fine gaps including 5, 6, 7, 8, 9, 10, 12 and 16. It does **not**
restrict everything to a 4/8-point grid.

Source typography: Segoe UI Variable Text below 18 points, Segoe UI Variable
Display at 18 or above. Weights include regular 400 and semibold 600. Source
icons use Segoe Fluent Icons (MDL2 fallback); this port retains painted icons.
Text is vertically centered, single-line text is ellipsized, wrapping is explicit,
and DirectWrite tabular figures stabilize clocks and percentages.

| Role | Source size / weight | khoai-bar |
| --- | --- | --- |
| Body/button/tile title | 13 / 400 or 600 | 13; emphasis through egui strong text |
| Bar time | 13.5 / 600 | 13.5 |
| Compact two-line time / date | 12.5 / 600, 11 / 400 | single-line date beside time retained |
| Tile subtitle / secondary label | 11.5 or 12.5 / 400 | 11.5 caption, 13 date |
| Quick panel heading | 15 / 600 | 15 calendar header |
| Display family threshold | 18 | 18 timer; 32 live clock is a khoai-bar hero choice |

Load the first available Vietnamese-capable TTF: DejaVu Sans, Noto Sans Regular,
then Ubuntu Regular, ahead of egui defaults in proportional and monospace fallback
lists. Keep font metrics from the actual loaded font for measurement; do not
copy Windows font paths. Reserve the width of `100%` for CPU telemetry. The
font-family and 600-weight rendering are platform adaptations, not identical
Segoe glyph rasterization.

The existing 56-point bar, 28-point configured corner limit, 10-point symmetric
vertical margins, 14-point island gaps, 20-point edge margins and 40-point dock
icons remain configured defaults. Ordinary rendered islands cap corners at 24;
circular Hide/Pin and Settings retain radius `bar_height/2`. Inner type, 16-point
panel padding, 384-point preferred popup width, 28-point timer buttons and
14-point control radii follow the source proportions. The calendar retains
36-point day cells and 8-point horizontal gaps, fitted by measured content.

## Exact motion tokens

All springs have unit mass; omega is in radians/second, zeta is dimensionless.

| Role | omega | zeta |
| --- | --- | --- |
| Panel/open | 15 | 0.78 |
| Retreat/close | 19 | 1.0 |
| Follow | 22 | 0.82 |
| Verse | 11 | 0.85 |
| Emerge at proximity `near` | `23 + 4*near` | `0.78 - 0.24*near` |
| Sink | 18 | 1.0 |
| Bounce | 25 | 0.42 |
| Swing | 13 | 0.5 |
| Hover/press feedback | 32 | 1.0 |

Relaxed/normal/snappy speed factors are `0.72 / 1 / 1.4`: multiply omega by the
factor and divide durations by it. Calm forces zeta to 1; reduced motion uses
instant values. Exact source durations: content in 150 ms, out 80 ms, popover
140 ms, verse 240 ms, sinking 260 ms, hop 520 ms, bloom 420 ms, flight 560 ms.
Wave delay is `clamp(far/8, 0, 120)` ms. Sink run-up is
`omega * (0.36 + 0.22*near)`; calm/reduced disable it. Calm also disables hop and
flight. General easing control points are `(0.16, 1)` and `(0.3, 1)`.
Source glass press scale is `0.955`; pop-in starts at `0.93`, pop-out ends at `0.96`.
Animated frame squeeze insets by `line/2 + by`.

This port uses normal-speed panel, retreat, and feedback springs. Other tokens
are documented reference values, not additional animations or configuration.
Collapsed-island hover goes to white alpha `0.065`; press goes to `0.12`
using the feedback spring. The expanded Clock card has no whole-surface feedback overlay.
Whole-island press scaling is deliberately omitted to keep the fixed taskbar
baseline and click geometry unchanged.

For displacement `d = x0 - target`, time `t`, omega `w`, and damping `z`:

- Critical (`abs(z-1) < 0.001`): `c = v0 + w*d`, `e = exp(-w*t)`;
  `x = target + (d + c*t)*e`, `v = (c - w*(d + c*t))*e`.
- Underdamped: `wd = w*sqrt(1-z*z)`, `b = (v0 + z*w*d)/wd`,
  `e = exp(-z*w*t)`, `q = e*(d*cos(wd*t) + b*sin(wd*t))`;
  `x = target + q`, `v = -z*w*q + e*wd*(b*cos(wd*t) - d*sin(wd*t))`.
- Overdamped: `q = w*sqrt(z*z-1)`, `r1 = -z*w+q`, `r2 = -z*w-q`,
  `c2 = (v0-r1*d)/(r2-r1)`, `c1 = d-c2`;
  `x = target + c1*exp(r1*t) + c2*exp(r2*t)`,
  `v = c1*r1*exp(r1*t) + c2*r2*exp(r2*t)`.

At `t <= 0`, return the supplied `(x0,v0)`. Interruption samples **both** values
at the same `Instant` and uses them as the new initial conditions. Unchanged
targets do not restart a spring. Instant completion requires position error
below `1e-4` and speed below `1e-3`. Source settle cutoff is
`-ln(0.0005)/decay`, where decay is `z*w` up to critical damping and
`w*(z-sqrt(z*z-1))` above it. That is approximately 650 ms for panel and 400 ms
for retreat, not a fixed 180 ms transition. Panel overshoot is about 2%; retreat
from rest does not overshoot, but retained incoming velocity may briefly continue
the previous direction. The source's compositor period is `1/omega`, not
`2*pi/omega`; egui evaluates the analytical math directly.

## Shared card geometry and preserved interactions

`Morph` stores five spring channels `(x, y, width, height, corner_radius)`.
Offsets are relative to the collapsed pill's origin; this lets the entire bar
slide without disturbing local spring velocities. Source glass uses equivalent
anchor coordinates `(px, py, w, h, r)` and position `(px-w*ax, py-h*ay)`.
One frame time samples all channels. Fill, rim, content clip, neighbor displacement
and X11 input mask use that same rendered rectangle. Monitor limits bound visible
overshoot; they never alter the stored spring trajectory.

- The stable monitor-height transparent viewport is never resized for a morph.
  Row top remains `viewport_height - bottom_margin - bar_height + hide_offset`.
  The reserved strut remains `bar_height + 2*bottom_margin` while pinned.
- Right-half cards hold their right edge and move left neighbors; left-half cards
  hold their left edge and move right neighbors. Neighbors follow actual spring
  bounds, including overshoot, and keep their row height/baseline.
- The dock centers at monitor midpoint at rest and returns there on collapse.
  Running underlines are painted overlays, with a wider/brighter focused
  underline. They never move icon centers. Hide/Pin remains circular.
- **Seamless dock expansion (no detached popovers):** Hovering the right-side
  `^` control expands the dock pill **itself** upward as one unified `Morph`
  container anchored to the fixed bottom baseline—never render a separate
  floating card or a title header (e.g., no `"Pinned / quick apps"` label).
  Inside the expanded dock, keep pinned apps and unpinned running apps strictly
  separated in two side-by-side grids (left-to-right, top-to-bottom) divided by
  a full-height vertical line:
  - **Left zone (Pinned apps):** uncapped in config; display up to **6 columns
    × 3 rows** (18 items) when expanded.
  - **Right zone (Unpinned running apps):** display up to **3 columns × 3 rows**
    (9 items) when expanded.
  - Opening the left 4-dot App Launcher mirrors this same full pinned + unpinned
    running layout with the tall divider at the bottom of the launcher.
  - Update the X11 Shape `Input` mask to match the unified expanded rectangle
    and use a ~120 ms hover-intent delay to avoid flicker.
- Manual mode starts pinned; Hide clears the strut and Pin restores it. Autohide,
  smart visibility, global pointer hysteresis and configured delays remain intact.
- X11 Shape includes current card and island/control input rectangles; transparent
  gaps and shadows remain click-through. Global left/right click observation never
  grabs or consumes the click destined for another window.
- Escape, the clock/bottom strip, or an outside left/right click closes the card.
  There is no visible Close button. Collapsed clock text stays absent until the
  closing spring settles; card content paints above its fill at full opacity.

The Date/Time card contains live time, full date, a centered six-row monthly
calendar with an indigo today badge, Today, and World Clocks. Media stays in
its own island. Calendar months reserve six week rows, so month navigation
leaves card height steady. Measure content at the target width, then add
16-point padding on both sides and a 12-point empty clickable bottom strip.
Height is bounded by monitor space, and overflow scrolls. A background worker
reads GNOME Clocks settings and time zones, then publishes cached rows with
city time and signed local offset. The empty card opens GNOME Clocks to add
locations; a populated card opens the same app. Both cards use dark slate fill.
