# Icon

`agentum-notes.svg` is the source. The PNGs are renders of it (the Mac build makes `AppIcon.icns` from the 1024px one); after changing the SVG, render them again:

    rsvg-convert -w 1024 -h 1024 agentum-notes.svg -o agentum-notes-1024.png
    rsvg-convert -w 256 -h 256 agentum-notes.svg -o agentum-notes-256.png
