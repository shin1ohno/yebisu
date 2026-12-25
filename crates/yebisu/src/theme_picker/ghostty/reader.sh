# Reads the colour lines of the Ghostty config. Fixed text: nothing from the
# app, a config or a theme name is ever evaluated. It writes nothing. No
# single quote: it travels inside single quotes (read.rs, command).
set -f
LC_ALL=C
export LC_ALL
PATH=/usr/bin:/bin:$PATH
filter=$(printf "$2")
nl="
"
IFS=$nl
command -v awk >/dev/null 2>&1 || exit 49
case "$HOME" in *"$nl"*) exit 46 ;; /*) ;; *) exit 46 ;; esac
case "$XDG_CONFIG_HOME" in *"$nl"*) exit 46 ;; /*) base=$XDG_CONFIG_HOME ;; *) base=$HOME/.config ;; esac
mac="$HOME/Library/Application Support/com.mitchellh.ghostty"

# The colour lines of one regular file, at most 64 KiB of it.
scan() {
    [ -r "$2" ] || exit 46
    [ "$(($(head -c 65537 "$2" | wc -c)))" -le 65536 ] || exit 45
    out=$(head -c 65536 "$2" | awk -v mode="$1" "$filter") || exit 49
}

# Ghostty reads its own files first, then every include in the order found,
# so an include wins over the file that names it.
queue="0 $base/ghostty/config${nl}0 $base/ghostty/config.ghostty${nl}0 $mac/config${nl}0 $mac/config.ghostty$nl"
seen=$nl
steps=0
files=0
theme=
colours=
while [ -n "$queue" ]; do
    item=${queue%%"$nl"*}
    queue=${queue#*"$nl"}
    depth=${item%% *}
    path=${item#* }
    steps=$((steps + 1))
    [ "$steps" -le 64 ] || exit 48
    [ -f "$path" ] || continue
    dir=$(CDPATH= cd -P "${path%/*}/" 2>/dev/null && pwd -P) || continue
    path=$dir/${path##*/}
    case "$seen" in *"$nl$path$nl"*) continue ;; esac
    seen=$seen$path$nl
    files=$((files + 1))
    [ "$files" -le 16 ] || exit 48
    scan config "$path"
    for line in $out; do
        case "$line" in
            "c "*) colours=$colours${line#c }$nl ;;
            "t "*) theme=${line#t } ;;
            "i "*)
                next=${line#i }
                case "$next" in
                    "~/"*) next=$HOME/${next#"~/"} ;;
                    /*) ;;
                    *) next=$dir/$next ;;
                esac
                [ "$depth" -lt 8 ] || exit 48
                queue=$queue$((depth + 1))" "$next$nl
                ;;
        esac
    done
done
[ "$files" -gt 0 ] || exit 44

# A theme is one file name in a fixed list of directories. The filter turns
# any other name into "/".
if [ -n "$theme" ]; then
    [ "$theme" != / ] || exit 47
    own=$colours
    colours=
    found=
    for dir in \
        "$base/ghostty/themes" \
        "${GHOSTTY_RESOURCES_DIR:-none}/themes" \
        "/Applications/Ghostty.app/Contents/Resources/ghostty/themes" \
        "$HOME/Applications/Ghostty.app/Contents/Resources/ghostty/themes" \
        "$HOME/.local/share/ghostty/themes" \
        "/usr/local/share/ghostty/themes" \
        "/usr/share/ghostty/themes" \
        "/opt/homebrew/share/ghostty/themes" \
        "/home/linuxbrew/.linuxbrew/share/ghostty/themes" \
        "$HOME/.nix-profile/share/ghostty/themes" \
        "/run/current-system/sw/share/ghostty/themes" \
        "/snap/ghostty/current/share/ghostty/themes"; do
        case "$dir" in /*) ;; *) continue ;; esac
        [ -f "$dir/$theme" ] || continue
        found=1
        scan theme "$dir/$theme"
        for line in $out; do
            colours=$colours${line#c }$nl
        done
        break
    done
    [ -n "$found" ] || exit 47
    # The config wins over its theme.
    colours=$colours$own
fi
printf "ghostty-colours 1\n%send\n" "$colours"
