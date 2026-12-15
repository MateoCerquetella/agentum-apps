# Icon

`agentum-passwords.svg` is the source. The PNGs are renders of it (the Mac build makes `AppIcon.icns` from the 1024px one); after changing the SVG, render them again:

    rsvg-convert -w 1024 -h 1024 agentum-passwords.svg -o agentum-passwords-1024.png
    rsvg-convert -w 256 -h 256 agentum-passwords.svg -o agentum-passwords-256.png
