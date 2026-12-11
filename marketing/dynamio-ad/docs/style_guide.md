# Style guide (from snaptik_7633055989180288278_v3.mp4)

## Rhythm
One continuous shot, 11.2 s, zero hard cuts (cuts.json). All change comes from the camera: push-ins,
lateral tracking, pull-backs. New information every ~1.5-2 s (logo, input card, typing, send button,
code, tagline, logo). We keep that: **no hard cuts**; every feature is reached by a camera move or a
push-through, landing on the beat grid (132 bpm, 0.455 s/beat).
Holds: the logo breathes ~1 s before the camera moves; the tagline holds ~1.5 s.

## Motion vocabulary
- Entrances: elements rise 20-40 px while sharpening from a blur (depth-of-field pull), ~0.5 s,
  SPRING.gentle, no overshoot on UI; a light 4-6% overshoot only on small accents (keycaps, toggles).
- Exits: the camera pushes *through* the current element (log zoom, 1.0 -> 3-4x) and the next scene
  resolves out of the blur behind it.
- Easing: long, soft decelerations (E.outCubic / outQuint); nothing snaps.
- Camera: slow push on every hold (2-4 % per second), hard push-ins between features, tracking pans
  that follow the action (the reference follows the typed text to the right).
- **Signature move:** text typed glyph by glyph; each new glyph flares gold and cools to white over
  ~0.4 s while the camera tracks the caret.

## Composition
Centred subject, huge scale contrast (a 40 px UI bar fills the frame width at 3x). UI is floated on the
dark field, never in a device frame. Close crops on real UI details (search field, toggle, media chip).
Thin glossy highlight along the top edge of each card (1 px, white 35 %, fading to the sides).

## Colour + texture
Near-black field (#0b0907) with two or three large, very soft golden light blooms drifting slowly
(radial, 30-60 % of frame, amber #c8862e -> transparent). Dynamio's own theme supplies the accent:
peach #e8b48a (buttons, active pills) on warm charcoal cards (#2a2420). One accent only (peach/gold).
Subtle film grain in post. Depth by blur: background layers blurred, focus plane sharp.

## Type in motion
Two faces: Segoe UI Variable Display (wordmark, headlines, semibold 600-700) and Segoe UI Variable
Text (captions, 500). Headlines per glyph with the gold flare; captions per word, rising 12 px.
Captions sit low-centre, 44-56 px at 1080p, tracking +1 %.

## Do / don't
- Do: move the camera continuously; push through one feature into the next.
- Do: use the real snapshots at their own scale or larger, with the top-edge highlight.
- Do: let the gold flare be the only "glow" in the film (on type), never on UI chrome.
- Don't: hard-cut or flash between features.
- Don't: centre a title on a plain gradient; type always shares the frame with UI or the blooms.
- Don't: fade things in from nothing; entrances move and focus-pull.
