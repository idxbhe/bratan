# Bratan terminal profile icons

The client embeds these PNGs in the executable. To regenerate them with
Python and Pillow, run `python scripts/make-profile-icons.py` from the project
root with the original `profile-icons/` folder present. The script records the
source filename for each output. It keeps the aspect ratio and alpha channel,
limits the longest side to 48 pixels and removes ancillary metadata.

The selection uses the largest frame in `cmd.ico`, the shell-specific Git Bash
artwork, and the high-resolution Debian, Linux, NixOS, Raspberry Pi and Ubuntu
images in preference to the smaller duplicates.

## Credits

- [Icons8](https://icons8.com/) supplied the icons identified by the
  `icons8-` filenames for CentOS, Docker, Kali Linux, Linux Mint, Red Hat
  and SUSE.
- The Windows Command Prompt and PowerShell artwork represents Microsoft
  products. Git Bash represents Git for Windows. The Linux mascot Tux is
  credited to Larry Ewing. The other distribution and project logos identify
  AlmaLinux, Alpine Linux, Arch Linux, Cygwin, Debian, Kubuntu, NixOS,
  Raspberry Pi and Ubuntu.
- The SSH image comes from `ssh-96.png` in the supplied collection. The source
  folder includes no separate author or licence file for that image.

The artwork retains its original ownership. The supplied files do not
establish redistribution terms for the entire collection. Check the original
sources before publishing a release. The packaged credits are in
[THIRD-PARTY-NOTICES.txt](../../packaging/THIRD-PARTY-NOTICES.txt).
