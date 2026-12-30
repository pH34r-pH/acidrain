# Desktop architecture review

Reviewed the desktop path at commit 42fcd09 and exercised the changes on Windows 11 with two 2560 by 1440 displays.

## Findings and fixes

| Finding | Effect | Change |
| --- | --- | --- |
| Panel arrays, monitor roles and spectrum bounds lived in different parts of the program. | Adding a desktop required recompilation. Moving a launcher could pick the wrong app group. | The same typed JSON format describes Classic, Netrunner and local profiles. Screens choose their background, panels, placement and launcher groups. |
| Rendering used global coordinates and inferred anchoring from magic numbers. | A shifted or resized widget could leave its hit area behind. | Each panel draws in local units. One placement maps drawing, clicks and clipping to the work area. |
| The animation loop allocated a list of panel rectangles on every frame and assumed audio was always visible. | A static layout could still pay for motion and audio work. | Keep visible rectangles across frames. Skip city flow on cube displays and stop audio capture when neither a spectrum nor an animated cube is visible. |
| A failed rebuild could terminate the desktop. | A transient drawing failure during a layout or display switch could require restarting the process. | Build the replacement before discarding the old background. Log and retry failed builds. Reject invalid layouts before applying them. |
| A fabricated draw operation forced repaints. | The cache mixed drawing and invalidation state. | Each view tracks whether it needs repainting. Cache operations only after successful presentation. |

## Extension boundaries

For a new composition, copy either profile and change its JSON. File changes are checked on the existing settings tick. A profile contains no commands, scripts or credential references. Keep application targets, external meter commands and theme settings in the user's configuration.

For a new reading, first consider the T3 feed or JSON meter interface. For a new widget, add its identifier and intrinsic dimensions in `scene.rs` and render using local coordinates and the existing snapshot. Keep collector I/O outside drawing. Add a demo case and a test for absent data and hit zones.

For new artwork, add a background choice in `layout.rs` and a rendering path in `main.rs`. The Netrunner chamber caches its static background. A separate software renderer updates only the center. Matching displays share a frame when the pixels behind the moving geometry match. The two city views share a panorama renderer that still owns its internal geography. Native widget types and new rendering algorithms require Rust changes. Chart internals are fixed designs that scale as a unit. Profiles do not provide scripting or arbitrary overlapping layers.

## Verification

The layout tests check the original two-screen coordinates, single and repeated screens, negative monitor origins, taskbar insets, wide and portrait work areas, scaled coordinate round trips, custom layouts and invalid inputs. The render check generates ten demo bitmaps covering both desktops, streaming and bare city templates. It checks image headers, dimensions and distinct outputs. Visual inspection is still needed for text alignment and contrast.

On Anchorage, two consecutive 20-second samples of the same running desktop process gave the following results during the original layout review, before the animated cube was introduced.

| Profile | Total machine CPU | Working set at sample end |
| --- | ---: | ---: |
| Classic | 0.429% | 86.3 MiB |
| Netrunner | 0.107% | 80.8 MiB |

A later 20-second sample of the animated Netrunner profile on the same two displays measured 0.315% total CPU and 80.8 MiB working set. The shared-frame test checks that matching displays advance once per tick and can continue when either one is covered.

CPU is the process CPU-time delta divided by elapsed time and logical processor count. These samples exclude the separate collector process. Foreground coverage, audio activity and other workloads can affect the result. Treat this as a local smoke test.
