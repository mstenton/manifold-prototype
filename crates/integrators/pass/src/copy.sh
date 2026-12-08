# Run as: sh -c "$this" sh ENTRY FIELD SECONDS
#
# Detached from the launcher, so that it can close and a passphrase prompt can
# have the keyboard. The secret stays in this shell: it reaches other programs
# only through pipes, never an argument list.
entry=$1 field=$2 seconds=$3

say() { notify-send -a Manifold "Manifold" "$1" >/dev/null 2>&1; }
fail() { say "$1"; exit 1; }

# The value of the first `key: value` line, after the password, whose key is
# one of the words given.
recorded() {
    printf '%s\n' "$content" | awk -v keys=" $1 " '
        NR > 1 && (colon = index($0, ":")) {
            key = tolower(substr($0, 1, colon - 1))
            gsub(/^[ \t]+|[ \t]+$/, "", key)
            if (index(keys, " " key " ")) {
                value = substr($0, colon + 1)
                gsub(/^[ \t]+|[ \t\r]+$/, "", value)
                print value
                exit
            }
        }'
}

if [ "$field" = code ]; then
    value=$(pass otp -- "$entry") || fail "No one-time code for $entry"
else
    content=$(pass show -- "$entry") || fail "Could not read $entry"
    case $field in
        password) value=$(printf '%s\n' "$content" | head -n 1) ;;
        username) value=$(recorded "user username login email") ;;
        url | open) value=$(recorded "url website") ;;
    esac
fi
[ -n "$value" ] || fail "$entry records no $field"

if [ "$field" = open ]; then
    case $value in
        *://*) ;;
        *) value=https://$value ;;
    esac
    exec xdg-open "$value" >/dev/null 2>&1
fi

# Marked sensitive, so a clipboard history leaves it out.
printf '%s' "$value" | wl-copy --sensitive || fail "Could not copy from $entry"
say "Copied $field of $entry. Clears in $seconds seconds."
sleep "$seconds"
# Only if nothing else has been copied since.
[ "$(wl-paste -n 2>/dev/null)" = "$value" ] && wl-copy --clear
