# shellcheck shell=bash
# Shared by scripts/staging/*: where things are, and small helpers. Sourced, never run.
#
# Everything a run makes is named after STAGING_ID and lives in $STAGING_WORK, so a run cleans up only its own.

: "${STAGING_WORK:?STAGING_WORK: the folder of the run}"
: "${STAGING_ID:?STAGING_ID: the name of the run}"
# Written by cluster-up, read by the others.
env_file=$STAGING_WORK/staging.env
# shellcheck disable=SC1090 # written by cluster-up
[ -f "$env_file" ] && . "$env_file"
# From staging.env, once cluster-up has written it.
srv_ip=${srv_ip:-} prov=${prov:-} agents=${agents:-1}


# shellcheck disable=SC2034 # used by the scripts that source this
{
  net=fl-stg-$STAGING_ID
  srv=fl-stg-srv-$STAGING_ID
  s3=fl-stg-s3-$STAGING_ID
  pg=fl-stg-pg-$STAGING_ID
  app=fl-stg-app-$STAGING_ID
}
export KUBECONFIG=$STAGING_WORK/kubeconfig

step() { echo "== $(date -u +%H:%M:%S) $*"; }
note() { echo "   $*"; }
# A step a customer can't do yet, filled in by the operator: says so and names the story that replaces it. The
# journey's summary lists every one.
by_hand() {
  local story=$1
  shift
  echo "   BY HAND ($story): $*"
  echo "$story: $*" >>"$STAGING_WORK/by-hand.txt"
}
# What broke, for the summary; the run goes on where it can.
broke() {
  echo "   BROKE: $*"
  echo "$*" >>"$STAGING_WORK/broke.txt"
}
k() { docker exec -i "$srv" kubectl "$@"; }
agent_name() { echo "fl-stg-agt$1-$STAGING_ID"; }

# wait_until <what> <seconds> <command...>: run the command every 2 seconds until it succeeds.
wait_until() {
  local what=$1 timeout=$2
  shift 2
  local deadline=$((SECONDS + timeout))
  until "$@" >/dev/null 2>&1; do
    if [ $SECONDS -gt "$deadline" ]; then
      echo "   timed out after ${timeout}s waiting for: $what"
      return 1
    fi
    sleep 2
  done
  note "$what ($((timeout - (deadline - SECONDS)))s)"
}

# The provisioner, as the account service reaches it, with the account service's key.
req() { "$FL_BIN/fleetlayer-cells" request "$1" "$prov$2" --key-id staging --key-file "$STAGING_WORK/request-key" ${3:+--body "$3"}; }

# The cell's public routes, as the operator makes them today (sc-10767): its plane, hooks and dashboard addresses through
# Traefik, with the run's wildcard certificate.
cell_ingress() {
  local cell=$1
  k apply -f - >/dev/null <<YAML
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: public, namespace: cell-$cell}
spec:
  tls: [{hosts: [$cell.cells.test, hooks-$cell.cells.test, $cell.dash.cells.test]}]
  rules:
    - host: $cell.cells.test
      http: {paths: [{path: /, pathType: Prefix, backend: {service: {name: control, port: {number: 7600}}}}]}
    - host: hooks-$cell.cells.test
      http: {paths: [{path: /, pathType: Prefix, backend: {service: {name: control, port: {number: 7601}}}}]}
    - host: $cell.dash.cells.test
      http: {paths: [{path: /, pathType: Prefix, backend: {service: {name: dashboard, port: {number: 7690}}}}]}
YAML
}
