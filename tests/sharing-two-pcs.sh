#!/bin/sh
# Two PCs and a router made up of network namespaces, cut off from the real network: runs the
# ignored test two_pcs_on_a_network_of_their_own on both PCs at once.
#   tests/sharing-two-pcs.sh <test program> [block|deaf|unheard|older-desktop|older-laptop]
# TWO_PCS_PAIR_ONLY=1: over once they are paired and connected.
# block: the PC that shows the code can't call the other one (as a firewall there would do).
# deaf: the PC that shows the code gets no calls: its firewall drops them without a word, as ufw does.
# unheard: the PC that types the code gets no calls and doesn't hear of the other one: its address is typed.
# older-…: that PC runs TWO_PCS_OLDER, the test program of an earlier Lodestar.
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
# (What comes in at a PC is dropped: its process, the protocol's number, the port.)
drops() {
    nsenter -t "$1" -n tc filter add dev eth0 parent ffff: protocol ip u32 \
        match ip protocol "$2" 0xff match ip dport "$3" 0xffff action drop
}
case "${2:-}" in
deaf)
    nsenter -t "$desktop" -n tc qdisc add dev eth0 ingress
    drops "$desktop" 6 28757
    ;;
unheard)
    nsenter -t "$laptop" -n tc qdisc add dev eth0 ingress
    drops "$laptop" 6 28757
    drops "$laptop" 17 5353
    export TWO_PCS_TYPED=10.77.0.2
    ;;
esac
run() {
    # (With its own list of network cards.)
    exec nsenter -t "$1" -n unshare -m sh -c 'mount -t sysfs net /sys && exec "$@"' sh \
        "$2" --ignored --nocapture two_pcs_on_a_network_of_their_own
}
on_desktop=$program
on_laptop=$program
case "${2:-}" in
older-desktop)
    on_desktop=$TWO_PCS_OLDER
    ;;
older-laptop)
    on_laptop=$TWO_PCS_OLDER
    ;;
esac
# (The earlier one doesn't look at this.)
case "${2:-}" in older-*) export TWO_PCS_WITH_OLDER=1 ;; esac
TWO_PCS_SHOWS=1 run "$desktop" "$on_desktop" > "$TWO_PCS/desktop.log" 2>&1 &
one=$!
run "$laptop" "$on_laptop" > "$TWO_PCS/laptop.log" 2>&1 &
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
