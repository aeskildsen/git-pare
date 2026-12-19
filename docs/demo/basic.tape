# The basic recording: list the stale branches of one repository, then delete
# them. Regenerate with `just demo` (see docs/DEVELOPING.md).
Output docs/demo/basic.gif

Set Shell bash
Set FontSize 18
Set Width 700
Set Height 520
Set Padding 20
Set TypingSpeed 60ms
Set Theme "Catppuccin Mocha"

Hide
Type "export PATH=$PWD/target/release:$PATH PS1='$ ' GIT_CONFIG_GLOBAL=/dev/null" Enter
Type "docs/demo/setup.sh /tmp/git-pare-demo && cd /tmp/git-pare-demo/code/api && clear" Enter
Sleep 2s
Show

Type "git branch" Enter
Sleep 2s
Type "git pare" Enter
Sleep 4s
Type "git pare --delete" Enter
Sleep 4s
Type "git branch" Enter
Sleep 4s
