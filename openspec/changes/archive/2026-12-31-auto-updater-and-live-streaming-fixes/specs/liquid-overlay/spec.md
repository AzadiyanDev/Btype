## ADDED Requirements

### Requirement: Deterministic Overlay Anchor Positioning Across Hide and Show Cycles
The desktop shell SHALL compute and apply the configured overlay anchor geometry before showing the overlay window and re-assert the target anchor position immediately after `overlay.show()` on every show cycle so window managers (including GNOME Mutter / XWayland) NEVER relocate the floating ring to screen center.

#### Scenario: Repeated Dictation Cycles Preserve Bottom-Center Anchor on GNOME Wayland
- **GIVEN** `overlay.anchor` is set to `bottom_center` on Linux GNOME Wayland (XWayland backend)
- **WHEN** the user triggers dictation, finishes (hiding the overlay), and triggers dictation again
- **THEN** the floating Liquid Ring SHALL appear anchored at `bottom_center` with the 48 px safe margin on both first show and every subsequent show without jumping to the middle of the screen.
