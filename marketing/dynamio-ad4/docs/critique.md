# Critique: Dynamio "switch to Linux?" ad (60 s)

## Round 1 (contact sheet every 2 beats + phone sheet)
Scores: hook 6, readability 7, motion 8, variety 8, brand accuracy 8, sound sync 7.
Worst three, fixed:
1. Behind ANTI-CHEAT the three dimmed lines still read and tangle with it -> they fall back to 12 %
   and blur when it lands; ANTI-CHEAT is centred.
2. In the full-screen moment the app covered the bar and dock before they moved, so "the bar gets
   out of the way" was never seen -> the bar and dock now slide away on top of the app, and back.
3. Bar styles at 0.86x were 34 px tall: unreadable on a phone -> 1.5x, centred on the clock,
   running off both edges, labels at the left.
Also: the first second was an empty field -> a terminal caret blinks from frame one and types the
first line.

## Round 2 (check frames + sync.py)
Scores: hook 8, readability 8, motion 8, variety 8, brand accuracy 8, sound sync 7.
Worst three, fixed:
1. The second dock caption sat on the dock at the bottom while the camera is close -> both dock
   captions at the top.
2. Dashboard whips were on fractional beats (sync -114 ms / +69 ms) -> moved to beats 93 and 95.
3. (kept, to fix with the voice) Lines tied to the VO (b90.1, b104.6) sit off the onset grid; they
   move when the recorded take is placed.

## Round 3 (contact + phone sheets after the fixes)
Scores: hook 8, readability 8, motion 8, variety 8, brand accuracy 8, sound sync 8.
Remaining, named:
1. The full-screen app is an empty dark plate (no game capture exists); the caption carries it.
   A real capture of a game running full screen would land "when you game" much harder.
2. Only two real palettes exist (sage from the peaks wallpaper, warm from the sunset), so "every
   colour" flips between those two instead of three.
3. Timing follows the script's planned times; once the take is in, every super and type hit moves
   to the spoken word (VO table at the top of film.js).
