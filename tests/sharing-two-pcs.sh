#!/bin/sh
# Two PCs and a router made up of network namespaces, cut off from the real network: runs the
# ignored test two_pcs_on_a_network_of_their_own on both PCs at once.
#   tests/sharing-two-pcs.sh <test program> [block]
# TWO_PCS_PAIR_ONLY=1: over once they are paired and connected.
# block: the PC that shows the code can't call the other one (as a firewall there would do).
set -eu
if [ -z "${TWO_PCS:-}" ]; then
    TWO_PCS=$(mktemp -d)
    export TWO_PCS
    trap 'rm -rf "$TWO_PCS"' EXIT
    unshare -Urnm --fork --pid --mount-proc "$0" "$@"
    exit
fi
program=$1
# (NetworkManager would tell of the real network.)
export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent
ip link set lo up
ip link add home type bridge
ip addr add 10.77.0.1/24 dev home
ip link set home up
pc() {
    unshare -n sleep 200 &
    eval "$1=$!"
    sleep 0.3
    ip link add "to$2" type veth peer name eth0 netns "$!"
    ip link set "to$2" master home up
    nsenter -t "$!" -n sh -c "ip link set lo up; ip addr add 10.77.0.$2/24 brd + dev eth0; ip link set eth0 up
        ip route add default via 10.77.0.1"
}
pc desktop 2
pc laptop 3
if [ "${2:-}" = block ]; then
    nsenter -t "$desktop" -n ip rule add ipproto tcp dport 28757 prohibit
fi
run() {
    # (With its own list of network cards.)
    exec nsenter -t "$1" -n unshare -m sh -c 'mount -t sysfs net /sys && exec "$@"' sh \
        "$program" --ignored --nocapture two_pcs_on_a_network_of_their_own
}
TWO_PCS_SHOWS=1 run "$desktop" > "$TWO_PCS/desktop.log" 2>&1 &
one=$!
run "$laptop" > "$TWO_PCS/laptop.log" 2>&1 &
two=$!
both() {
    n=0
    until [ -e "$TWO_PCS/$1-true" ] && [ -e "$TWO_PCS/$1-false" ]; do
        n=$((n + 1))
        if [ $n -gt 500 ] || ! kill -0 $one 2>/dev/null || ! kill -0 $two 2>/dev/null; then
            echo "FAILED before: $1"
            cat "$TWO_PCS/desktop.log" "$TWO_PCS/laptop.log"
            exit 1
        fi
        sleep 0.1
    done
    echo "$1 after $((n / 10)) s"
}
if [ -n "${TWO_PCS_PAIR_ONLY:-}" ]; then
    if wait $one && wait $two; then
        echo "both PCs passed"
        exit
    fi
    cat "$TWO_PCS/desktop.log" "$TWO_PCS/laptop.log"
    exit 1
fi
both connected
ip link set to3 down
touch "$TWO_PCS/pulled"
both alone
ip link set to3 up
touch "$TWO_PCS/plugged"
both again
touch "$TWO_PCS/done"
wait $one
wait $two
echo "both PCs passed"
