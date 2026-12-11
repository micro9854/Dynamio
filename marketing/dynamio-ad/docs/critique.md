# Critique log

Scores: hook / phone readability / motion / variety / brand accuracy / sound sync (1-10)

## Round 1 (first contact sheet)
5 / 6 / 6 / 7 / 8 / -
1. Dock broken: slot patches drew dark squares and icons sat 46 px below the pill. -> empty dock rebuilt per pixel from a clean bg column; sprites placed at full height.
2. Hook frame 0 was a far, blurry bar (pull-back already half done) and the drop landed on a tiny blurred page. -> frame 0 is now a 2.7x macro of the media chip; page spring starts at beat 7.7, stiffer.
3. Settings camera showed the gold field past the desktop's top edge. -> camera clamped to the desktop.

## Round 2 (detail stills)
8 / 7 / 7 / 8 / 8 / -
1. Caption sat on the launcher's tab row. -> launcher framed lower; tabs leave frame, caption sits over the empty list.
2. Dock pill had square black ends (corner pixels overwritten). -> only refill opaque pill pixels.
3. Launcher vanished on a hard cut at beat 19.6 while its icon flew to the dock. -> dock scene draws the receding launcher; the icon starts from the real Firefox row icon.
Also: keycaps enlarged (220/200/140 px, with "+"), wallpaper drift removed so the bar no longer clips.

## Round 3 (transition strips + sync)
8 / 8 / 8 / 8 / 8 / 8
1. End-card desktop card overlapped the wordmark's tops. -> card fades by beat 40.5.
2. sync.py: 18/33 hits within 20 ms, median 10.7 ms; the misses are soft ticks under busy drums, and the bell at 40.6 is meant to ring off the beat.
3. The wipe captions and the warm bar on the lake: the UI keeps the sunset theme after the wipe, because only that theme was captured (told to the user up front).
