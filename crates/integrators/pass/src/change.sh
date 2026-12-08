# Run as: sh -c "$this" sh DONE FAILED COMMAND...
#
# Detached from the launcher: re-encrypting or signing may need a passphrase.
done_message=$1 failed_message=$2
shift 2
if "$@" >/dev/null 2>&1; then
    message=$done_message
else
    message=$failed_message
fi
notify-send -a Manifold "Manifold" "$message" >/dev/null 2>&1
