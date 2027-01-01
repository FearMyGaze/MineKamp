# MineKamp UI Optimization Backlog

This file tracks UI polish and usability improvements. Functional MVP work
continues independently; items here are deferred until the MVP flow is complete.

## Priority 1 — Interaction defects

- [ ] **Map drag sensitivity:** normalize drag panning using the measured
  viewport width instead of the approximate `MAP_DRAG_WIDTH_PX` constant so the
  map follows the pointer 1:1 horizontally. Keep button panning precise.
- [ ] **Map status bar overlap:** reserve space for the map status bar outside
  the viewport, or add a bottom inset, so markers near the bottom edge are not
  hidden or blocked by the bar.
- [ ] **Cross-dimension selection summary:** when the selected player belongs
  to a different dimension than the active map tab, make the distinction more
  obvious in the summary or clear the map selection on dimension switch.

## Priority 2 — Map and navigation polish

- [ ] Add scroll-wheel and pinch zoom anchored at the pointer or viewport
  center.
- [ ] Move the empty-state message away from compass labels so it never
  overlaps `W`/`E`/`N`/`S`.
- [ ] Add grab/grabbing cursor states for drag panning.
- [ ] Add keyboard navigation for panning, zooming, reset and recentering.

## Priority 3 — General UI consistency

- [ ] Replace text glyph icons with native SVG icons.
- [ ] Add full keyboard focus traversal and accessibility labels across all
  controls and overlays.
- [ ] Review dense panels at the minimum window size and improve responsive
  wrapping where needed (for example, the Performance "JVM heap" card wraps
  "Unavailable" mid-word at typical window widths).
- [ ] Add consistent empty/loading/error state presentation across all
  sections.
- [ ] Add confirmation-dialog keyboard shortcuts (Escape to cancel, Enter for
  the safe default).
- [ ] Polish form validation feedback so errors appear next to the relevant
  field instead of only in global notices.

## Priority 4 — Longer-term enhancements

- [ ] Player trail/history overlay on the map, clearly separated from live
  positions.
- [ ] Terrain/biome/tile rendering for the world map.
- [ ] Optional server-side telemetry integration for richer structured player
  updates.
- [ ] Performance history charts and export views.
- [ ] Audit log export (JSON/CSV) and date-range filtering UI.
