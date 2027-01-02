# Keeps only colour lines ("c "), and from a config also its include paths
# ("i ") and theme name ("t "), which never leave the host.
function trim(text) {
    sub(/^[ \t]+/, "", text)
    sub(/[ \t]+$/, "", text)
    return text
}
function unquote(text) {
    if (length(text) > 1 && text ~ /^".*"$/) return substr(text, 2, length(text) - 2)
    return text
}
function plain(name) {
    if (length(name) > 128 || index(name, "/") || index(name, "..") || name == ".") return "/"
    return name
}
{
    sub(/\r$/, "")
    line = trim($0)
    at = index(line, "=")
    if (line ~ /^#/ || !at || line ~ /[\001-\010\013-\037\177]/) next
    key = trim(substr(line, 1, at - 1))
    raw = trim(substr(line, at + 1))
    value = trim(unquote(raw))
}
mode == "config" && key == "config-file" {
    sub(/^\?/, "", raw)
    raw = unquote(raw)
    if (raw != "" && length(raw) <= 1024) print "i " raw
    next
}
mode == "config" && key == "theme" {
    count = split(value, sides, ",")
    paired = 0
    dark = "/"
    for (n = 1; n <= count; n++) {
        side = trim(sides[n])
        if (side ~ /^(light|dark):/) paired = 1
        if (side ~ /^dark:/) dark = trim(substr(side, 6))
    }
    if (paired && dark == "") dark = "/"
    print "t " plain(paired ? dark : value)
    next
}
key == "palette" {
    at = index(value, "=")
    slot = trim(substr(value, 1, at - 1))
    shade = trim(substr(value, at + 1))
    if (value == "" || (at && slot ~ /^[0-9][0-9a-fA-Fx]*$/ && length(slot) <= 5 && colour(shade))) emit(value)
    next
}
key == "background" || key == "foreground" || key == "cursor-color" || key == "bold-color" || key == "bold-is-bright" || key == "selection-background" || key == "selection-foreground" {
    # The cell-relative colours are what a colour left unset does here.
    if (value ~ /^cell-(fore|back)ground$/) value = ""
    if (value == "" || colour(value)) emit(value)
}
function colour(text) {
    return length(text) <= 32 && (text ~ /^#[0-9a-fA-F]+$/ || text ~ /^[0-9a-zA-Z][0-9a-zA-Z ]*$/)
}
function emit(text) {
    if (++lines <= 600) print "c " key " = " text
}
