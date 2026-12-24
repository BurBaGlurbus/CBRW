CBRW - Crab Game, rewritten from scratch in Rust
================================================

You need
  - Windows 10 or 11 (64 bit) and a graphics card with a Vulkan driver
  - your own copy of Crab Game, installed through Steam
  - the internet at the first start, and a few GB of free space

How to start
  1. Unpack the whole zip into a folder of your own, such as Documents\CBRW.
     Do not start CBRW.exe from inside the zip or move it out of its folder.
  2. Start CBRW.exe.

The first start takes a few minutes. CBRW downloads Python and a few packages
with the enclosed uv.exe and converts what it needs from your copy of Crab Game.
Players and maps follow when you first open Find Game or Start Game.

If it does not start
  - Windows may warn about an unknown program, because CBRW is not signed.
  - CBRW looks for Crab Game in all your Steam libraries. If it is somewhere
    else, set the environment variable CRAB_GAME_DIR to the folder that
    contains "Crab Game.exe".
  - Online play needs the running Steam client.

Everything CBRW makes is in the folder "target" beside CBRW.exe, together with
your settings. Take that folder along when you unpack a newer version.

Guide and bug reports: https://github.com/BurBaGlurbus/CBRW

CBRW was written with AI. It is a fan project and is not affiliated with or
endorsed by the makers of Crab Game. uv is made by Astral, see uv-LICENSE.txt.
