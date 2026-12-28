"""Prepare the bundled terminal profile icons from the supplied artwork (Pillow)."""

from pathlib import Path

from PIL import Image


ROOT = Path(__file__).resolve().parent.parent
SOURCES = {
    "almalinux": "almalinux.png",
    "alpine": "alpine.png",
    "arch": "arch.png",
    "centos": "icons8-centos-48.png",
    "cmd": "cmd.ico",
    "cygwin": "cygwin.png",
    "debian": "debian.png",
    "docker": "icons8-docker-container-48.png",
    "git-bash": "gitbash.png",
    "kali": "icons8-kali-linux-48.png",
    "kubuntu": "kubuntu.png",
    "linux": "linux.png",
    "linux-mint": "icons8-linux-mint-48.png",
    "nixos": "nixos.png",
    "opensuse": "icons8-suse-48.png",
    "powershell-7": "powershell7.png",
    "raspberry-pi": "raspberry.png",
    "red-hat": "icons8-red-hat-48.png",
    "ssh": "ssh-96.png",
    "ubuntu": "ubuntu.png",
    "windows-powershell": "powershell.png",
}


if __name__ == "__main__":
    output = ROOT / "assets" / "profile-icons"
    output.mkdir(exist_ok=True)
    for name, filename in SOURCES.items():
        with Image.open(ROOT / "profile-icons" / filename) as source:
            # Pillow opens the largest frame of a multi-resolution ICO.
            image = source.convert("RGBA")
        image.thumbnail((48, 48), Image.Resampling.LANCZOS)
        image.info.clear()
        image.save(output / f"{name}.png", optimize=True)
