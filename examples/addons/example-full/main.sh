#!/bin/sh
# Example Lodestar add-on for contract 2 (POSIX sh, no dependencies).
#
# Lodestar runs:  main.sh <command>   with a JSON request on stdin and reads one JSON reply from
# stdout. Anything written to stderr goes to the add-on's log (Add-ons → View log). See ../README.md.
#
# LODESTAR_CONTRACT says which contract the host speaks to us: "2" here. An older Lodestar
# doesn't set it and treats this add-on as a contract 1 library add-on; the replies below
# work for both (it ignores the fields it doesn't know).
set -eu

cmd="${1:-}"

# Started as the game itself (a game listed without "launch"): Lodestar runs
# `main.sh launch <game id>` with LODESTAR_ADDON_LAUNCH=1 and no request on stdin.
if [ "${LODESTAR_ADDON_LAUNCH:-}" = "1" ]; then
    echo "example-full: starting ${2:-?}" >&2
    exec sh -c 'sleep 2'
fi

request=$(cat)

json_str() { # json_str <key> <json>
    printf '%s' "$2" | sed -n "s/.*\"$1\"[[:space:]]*:[[:space:]]*\"\([^\"]*\)\".*/\1/p"
}

prefix=$(json_str prefix "${LODESTAR_ADDON_SETTINGS:-}")
[ -n "$prefix" ] || prefix="Demo"

case "$cmd" in
list)
    echo "example-full: list (contract ${LODESTAR_CONTRACT:-1})" >&2
    printf '{"games":['
    printf '{"id":"store-one","name":"%s Store Game","installed":true,' "$prefix"
    printf '"launch":{"program":"sh","args":["-c","sleep 2"]},'
    printf '"developer":"Demo Studio","publisher":"Demo Store","genres":["Demo"],'
    printf '"release_date":"2026-03-05","series":"Demo Saga","platform":"linux",'
    printf '"tags":["Cosy","Short","Relaxing"],"age_rating":"PEGI 3",'
    printf '"store_url":"https://example.org/demo-store/store-one",'
    printf '"links":[{"label":"Demo forum","url":"https://example.org/demo-store/forum"}],'
    printf '"extra":{"product_code":"DS-0001"},'
    # A claim: if Lutris installed this game from "demo-store", that Lutris entry is this game.
    printf '"same_as":{"source":"lutris","service":"demo-store","id":"store-one"},'
    printf '"description":"A demo game listed by the contract 2 example add-on. It waits two seconds and exits."}'
    printf ',{"id":"store-two","name":"%s Store Puzzle","installed":true,' "$prefix"
    printf '"developer":"Demo Studio","genres":["Demo","Puzzle"],"release_date":"2025-11",'
    printf '"can_install":false,'
    printf '"description":"Started through the add-on itself (main.sh launch store-two)."}'
    printf ']}\n'
    ;;
fetch)
    # Asked about one of our own games ("own": true, the id from our list), first, before
    # Lodestar looks anywhere else. Fill in what the list entry left out.
    id=$(json_str id "$request")
    echo "example-full: fetch $id" >&2
    case "$id" in
    store-two)
        printf '{"publisher":"Demo Store","tags":["Puzzle","Short"],"age_rating":"PEGI 3",'
        printf '"store_url":"https://example.org/demo-store/store-two"}\n'
        ;;
    *)
        printf '{}\n'
        ;;
    esac
    ;;
search)
    # Only our own games are described here: no results for other games' names.
    printf '{"results":[]}\n'
    ;;
launch)
    printf '{"launch":{"program":"sh","args":["-c","sleep 2"]}}\n'
    ;;
action)
    # One of the [[actions]] in addon.toml: {"id": <action id>, "game": <our game id>} ("game"
    # only for a "game" item). Answer {"ok": true}, {"open_url": "https://…"} or {"message": "…"}.
    action=$(json_str id "$request")
    game=$(json_str game "$request")
    echo "example-full: action $action ${game:-}" >&2
    case "$action" in
    open-page) printf '{"open_url":"https://example.org/demo-store/%s"}\n' "$game" ;;
    hello) printf '{"message":"Hello from the example add-on"}\n' ;;
    *) printf '{"error":"unknown action: %s"}\n' "$action" ;;
    esac
    ;;
*)
    printf '{"error":"unknown command: %s"}\n' "$cmd"
    exit 2
    ;;
esac
