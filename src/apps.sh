# Offer to set up the desktop apps on this computer. Runs on the other computer as the
# end of the script `connect` prints, after style.sh and with $name (the SSH name) and
# $agents set.
# In there it is one single-quoted word: no single quotes, and backslashes only before
# letters.
case "$(uname -s)" in
  Darwin) data="$HOME/Library/Application Support" ;;
  MINGW* | MSYS* | CYGWIN*) data="${APPDATA:-}" ;;
  *) data="${XDG_CONFIG_HOME:-$HOME/.config}" ;;
esac
has() { case " $agents " in *" $1 "*) ;; *) return 1 ;; esac; }
copy() {
  for tool in pbcopy clip.exe wl-copy xclip; do
    if command -v "$tool" >/dev/null 2>&1; then
      [ "$tool" != xclip ] || tool="xclip -selection clipboard"
      printf %s "$name" | $tool >/dev/null 2>&1
      return
    fi
  done
  return 1
}
code=$(command -v code || true)
app="/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"
if [ -z "$code" ] && [ -x "$app" ]; then code=$app; fi
remote_ssh=ms-vscode-remote.remote-ssh

claude= editor= opencode=
if has claude && [ -d "$data/Claude" ] && ! claude check "$name"; then
  claude=yes
fi
if [ -n "$code" ] && extensions=$("$code" --list-extensions </dev/null 2>/dev/null); then
  echo "$extensions" | grep -qix "$remote_ssh" || editor=yes
fi
if has opencode && [ -d "$data/ai.opencode.desktop" ]; then opencode=yes; fi

if [ -n "$claude$editor$opencode" ]; then
  heading "Dungeon can set up these apps on this computer"
  [ -z "$claude" ] || echo "  Claude Desktop    add the SSH name to ~/.claude/settings.json"
  [ -z "$editor" ] || echo "  VS Code           install the Remote - SSH extension"
  [ -z "$opencode" ] || echo "  OpenCode Desktop  copy the SSH name, to paste there"
  printf %s "${bold}Type y to do this, or press Enter to skip:$off "
  read -r answer || answer=
  case $answer in [yY] | [yY][eE][sS]) answer=yes ;; esac
  if [ "$answer" = yes ]; then
    echo
    if [ -n "$claude" ]; then
      if claude add "$name"; then
        ok "Claude Desktop: choose the SSH name in the environment menu of the Code tab."
        echo "     Restart Claude if it is open."
      else
        failed "Claude Desktop: ~/.claude/settings.json was left as it is."
        echo "    Add an SSH connection in the environment menu of the Code tab."
      fi
    fi
    if [ -n "$editor" ]; then
      if "$code" --install-extension "$remote_ssh" </dev/null >/dev/null 2>&1; then
        ok "VS Code: the Remote - SSH extension is installed."
      else
        failed "VS Code: could not install the Remote - SSH extension."
      fi
    fi
    if [ -n "$opencode" ]; then
      if copy; then
        ok "OpenCode Desktop: choose Add SSH server and paste."
      else
        failed "OpenCode Desktop: could not copy the SSH name. Choose Add SSH server and type it."
      fi
    fi
  fi
fi
