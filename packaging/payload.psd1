# Destination names shared by the staging script and the ZIP install scripts.
@{
    Binaries = @('bratan.exe', 'bratan-cli.exe', 'br.exe', 'OpenConsole.exe', 'conpty.dll')
    Support = @('payload.psd1', 'install.ps1', 'uninstall.ps1', 'setup.ps1', 'terminal.ps1', 'THIRD-PARTY-NOTICES.txt')
    Assets = @{
        'make-default-term.ps1' = 'scripts\make-default-term.ps1'
        'themes' = 'assets\themes'
        'bratan.ico' = 'assets\icon\bratan.ico'
        'profile-icons' = 'assets\profile-icons'
        'LICENSE-libghostty-rs.txt' = 'vendor\libghostty-rs\LICENSE'
    }
}
