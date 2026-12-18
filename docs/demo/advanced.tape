# The advanced recording: all repositories below a folder, the branches on
# the remote, a protected branch and the branch that is checked out.
# Regenerate with `just demo` (see docs/DEVELOPING.md).
Output docs/demo/advanced.gif

Set Shell bash
Set FontSize 18
Set Width 880
Set Height 680
Set Padding 20
Set TypingSpeed 60ms
Set Theme "Catppuccin Mocha"

Hide
Type "export PATH=$PWD/target/release:$PATH PS1='$ ' GIT_CONFIG_GLOBAL=/dev/null" Enter
Type "docs/demo/setup.sh /tmp/git-pare-demo && cd /tmp/git-pare-demo/code && clear" Enter
Sleep 2s
Show

Type "git pare" Enter
Sleep 4s
Type "git pare --fetch --remotes" Enter
Sleep 4s
Type "git -C web status -sb | head -1" Enter
Sleep 3s
Type "git pare --delete --switch web" Enter
Sleep 4s
Type "git -C web status -sb | head -1" Enter
Sleep 4s
