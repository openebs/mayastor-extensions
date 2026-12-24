#!/usr/bin/env bash

set -e

repo_add() {
  local -r url=$1
  local -r preferred_name=$2

  local repo
  if [ -z "$DRY_RUN" ] && [ "$($HELM repo ls -o yaml | yq "contains([{\"url\": \"$url\"}])")" = "true" ]; then
    repo=$($HELM repo ls -o yaml | yq ".[] | select(.url == \"$url\") | .name")
  else
    $HELM repo add "$preferred_name" "$url" > /dev/null
    repo=$preferred_name
  fi

  $HELM repo update > /dev/null || true

  echo "$repo"
}

TIMEOUT="5m"
WAIT=
DRY_RUN=
HELM_DRY_RUN=""
HELM_ARGS=
SCRIPT_DIR="$(dirname "$0")"
ROOT_DIR="$SCRIPT_DIR/../.."
CHART_DIR="$ROOT_DIR/chart"
CHART="$CHART_DIR/Chart.yaml"
CHART_SOURCE=$CHART_DIR
DEP_UPDATE=
RELEASE_NAME="mayastor"
K8S_NAMESPACE="mayastor"
FAIL_IF_INSTALLED=
HOSTED=
VERSION=
PULL_POLICY=
ENABLE_FIPS=
INS_LOKI="true"
DEFAULT_REGISTRY="https://openebs.github.io/mayastor-extensions"
HELM="helm"
KUBECTL="kubectl"

source "$ROOT_DIR/scripts/utils/helm.sh"

help() {
  cat <<EOF
Usage: $(basename "$0") [COMMAND] [OPTIONS]

Options:
  -h, --help                     Display this text.
  --timeout  <timeout>           How long to wait for helm to complete install (Default: $TIMEOUT).
  --wait                         Wait for helm to complete install.
  --dry-run                      Don't run any commands, output them only.
  --helm-dry-run                 Install helm with --dry-run.
  --dep-update                   Run helm dependency update.
  --fail-if-installed            Fail with a status code 1 if the helm release '$RELEASE_NAME' already exists in the $K8S_NAMESPACE namespace.
  --hosted-chart                 Install a hosted chart instead of the local chart.
  --version   <version>          Set the version/version-range for the chart. Works only when used with the '--hosted-chart' option.
  --registry  <registry-url>     Set the registry URL for the hosted chart. Works only when used with the '--hosted-chart' option. (Default: $DEFAULT_REGISTRY)
  --pull-policy <policy>         Set the image pull policy.
  --no-loki                      Don't deploy Loki.
  --upgrade                      Upgrade deployment if already exists.
  --fips                         Enable FIPS mode for the Mayastor components. Startup fails if the image was not built against a FIPS validated crypto module.
  --helm      <stringArray>      Pass Helm Args directly to the install/upgrade commands.

Examples:
  $(basename "$0")
EOF
}

echo_stderr() {
  echo -e "${1}" >&2
}

die() {
  local _return="${2:-1}"
  echo_stderr "$1"
  exit "${_return}"
}

prefix_args() {
  local prefix="$1"
  if [ -n "$prefix" ]; then
    prefix="$prefix."
  fi
  local sep=""
  for set in $(echo "${@:2}" | awk -F, '{ for(i=1; i<=NF; i++) print $i; }'); do
    echo -n "$sep$prefix$set"
    if [ -z "$sep" ]; then
      sep=","
    fi
  done
}

set_args() {
  echo -n "--set="
  prefix_args "" "$@"
}

loki_args() {
  local replicas=1
  local minio="true"
  local mode="standalone"
  if [ "$replicas" != 1 ]; then
    mode="distributed"
  fi

  if [ "$replicas" = "0" ] || [ "$INS_LOKI" = "false" ]; then
    echo -n "$(set_args "loki.enabled=false,alloy.enabled=false")"
    return 0
  fi

  echo -n "$(set_args "loki.loki.commonConfig.replication_factor=$replicas")" \
          "$(set_args "loki.singleBinary.replicas=$replicas")" \
          "$(set_args "loki.minio.mode=$mode") "

  if [ "$minio" = "true" ]; then
    echo -n "$(set_args "loki.minio.enabled=true,loki.minio.replicas=$replicas")"
    if [ "${MINIO_IMAGE_OVERRIDE:-}" = "true" ]; then
      echo -n " $(set_args "loki.minio.image.repository=docker.io/openebs/minio,loki.minio.mcImage.repository=docker.io/openebs/mc")"
    fi
  else
    echo -n "$(set_args "loki.loki.storage.type=filesystem")" \
            "$(set_args "loki.singleBinary.persistence.enabled=true")" \
            "$(set_args "loki.minio.enabled=false")"
  fi
}

while [ "$#" -gt 0 ]; do
  case $1 in
    -h|--help)
      help
      exit 0
      shift;;
    --timeout)
      shift
      test $# -lt 1 && die "Missing timeout value"
      TIMEOUT=$1
      shift;;
    --wait)
      WAIT="yes"
      shift;;
    --helm-dry-run)
      HELM_DRY_RUN=" --dry-run"
      shift;;
    --dry-run)
      DRY_RUN="yes"
      HELM="echo $HELM"
      KUBECTL="echo $KUBECTL"
      shift;;
    --dep-update)
      DEP_UPDATE="y"
      shift;;
    --fail-if-installed)
      FAIL_IF_INSTALLED="y"
      shift;;
    --hosted-chart)
      HOSTED=1
      shift;;
    --version*)
      if [ "$1" = "--version" ]; then
        test $# -lt 2 && die "Missing value for the optional argument '$1'."
        VERSION="$2"
        shift
      else
        VERSION="${1#*=}"
      fi
      shift;;
    --registry)
      if [ "$1" = "--registry" ]; then
        test $# -lt 2 && die "Missing value for the optional argument '$1'."
        REGISTRY="$2"
        shift
      else
        REGISTRY="${1#*=}"
      fi
      shift;;
    --pull-policy)
      shift
      test $# -lt 1 && die "Missing pull policy"
      PULL_POLICY="$1"
      shift;;
    --no-loki)
      INS_LOKI="false"
      shift;;
    --fips)
      ENABLE_FIPS="true"
      shift;;
    --helm)
      shift
      test $# -lt 1 && die "Missing helm args"
      HELM_ARGS="${HELM_ARGS:-} $1"
      shift;;
    --upgrade)
      HELM_UPGRADE="true"
      shift;;
    *)
      die "Unknown argument $1!"
      shift;;
  esac
done

if [ -n "$VERSION" ] && [ -z "$HOSTED" ]; then
  die "The ``--version <vers>`` option may be used with the ``--hosted-chart`` option only"
fi
if [ -n "$REGISTRY" ] && [ -z "$HOSTED" ]; then
  die "The ``--registry <url>`` option may be used with the ``--hosted-chart`` option only"
fi

DEP_UPDATE_ARG=
if [ -n "$DEP_UPDATE" ]; then
  DEP_UPDATE_ARG="--dependency-update"
else
  helm_dep_update
fi

if [ -n "$WAIT" ]; then
  WAIT_ARG=" --wait --timeout $TIMEOUT"
fi

VERSION_ARG=
if [ -n "$HOSTED" ]; then
  if [ -n "$VERSION" ]; then
    VERSION_ARG="--version $VERSION"
  fi
  if [ -z "$REGISTRY" ]; then
    REGISTRY=$DEFAULT_REGISTRY
  fi
  CHART_SOURCE="$(repo_add "$REGISTRY" "mayastor")/mayastor"
  DEP_UPDATE_ARG=

  # Hosted charts >= 2.9.0 and < 2.12.2 use minio images from quay.io/minio which are no longer
  # available. Switch these out for the images from the docker.io/openebs mirror.
  MINIO_IMAGE_OVERRIDE=
  # Similarly, hosted charts < 2.9.2 use an etcd image from docker.io/bitnami which is no longer available.
  ETCD_IMAGE_ARG=
  HOSTED_CHART_VERSION=
  if [ -n "$VERSION" ] && [ "$(semver validate "$VERSION")" = "valid" ]; then
    HOSTED_CHART_VERSION="$VERSION"
  elif [ -z "$DRY_RUN" ]; then
    HOSTED_CHART_VERSION=$($HELM search repo "$CHART_SOURCE" ${VERSION:+--version "$VERSION"} -o yaml | yq '.[0].version // ""')
  fi
  if [ -n "$HOSTED_CHART_VERSION" ] && [ "$(semver validate "$HOSTED_CHART_VERSION")" = "valid" ]; then
    if [ "$(semver compare "$HOSTED_CHART_VERSION" "2.9.0")" -ge 0 ] && [ "$(semver compare "$HOSTED_CHART_VERSION" "2.12.2")" -lt 0 ]; then
      MINIO_IMAGE_OVERRIDE="true"
    fi
    if [ "$(semver compare "$HOSTED_CHART_VERSION" "2.9.2")" -lt 0 ]; then
      ETCD_IMAGE_ARG="$(set_args "etcd.image.repository=openebs/etcd")"
    fi
  else
    echo_stderr "WARNING: Couldn't determine the hosted chart version, skipping minio and etcd image overrides"
  fi
fi

if [ -n "$PULL_POLICY" ]; then
  PULL_POLICY_ARG="--set image.pullPolicy=$PULL_POLICY"
fi

FIPS_ARG=
if [ -n "$ENABLE_FIPS" ]; then
  FIPS_ARG="--set security.fips.enabled=$ENABLE_FIPS"
fi

if [ -z "$DRY_RUN" ] && [ "$($HELM ls -n "$K8S_NAMESPACE" -o yaml | yq "contains([{\"name\": \"$RELEASE_NAME\"}])")" = "true" ]; then
  already_exists_log="Helm release $RELEASE_NAME already exists in namespace $K8S_NAMESPACE"
  if [ -n "$FAIL_IF_INSTALLED" ]; then
    die "ERROR: $already_exists_log" 1
  fi
  echo "$already_exists_log"
  HELM_EXISTS="true"
fi

if [ "${HELM_EXISTS:-}" != "true" ] || [ "${HELM_UPGRADE:-}" = "true" ]; then
  if [ "${HELM_EXISTS:-}" = "true" ]; then
      echo "Upgrading Mayastor Chart"
      HELM_CMD="upgrade"
  else
      echo "Installing Mayastor Chart"
      HELM_CMD="install"
  fi

  LOKI_ARGS=$(loki_args)

  # A single nats replica is enough for testing. The nats chart 0.x (used by the older hosted charts) reads
  # "nats.cluster.*", whereas the nats chart 2.x (used by the current chart) reads "nats.config.cluster.*". Set both,
  # so that the right ones apply to whichever chart is installed.
  # TODO: Remove the old "nats.cluster.*" values once the next release, which has the nats chart 2.x, is published, as
  # there will be no hosted chart with the nats chart 0.x to install anymore.
  set -x
  $HELM "$HELM_CMD" "$RELEASE_NAME" "$CHART_SOURCE" -n "$K8S_NAMESPACE" --create-namespace \
       --set="etcd.livenessProbe.initialDelaySeconds=5,etcd.readinessProbe.initialDelaySeconds=5,etcd.replicaCount=1" \
       --set="obs.callhome.enabled=true,obs.callhome.sendReport=false,localpv-provisioner.analytics.enabled=false" \
       --set="eventing.enabled=true" \
       --set="nats.cluster.enabled=false,nats.cluster.replicas=1" \
       --set="nats.config.cluster.enabled=false,nats.config.cluster.replicas=1" \
       $LOKI_ARGS ${ETCD_IMAGE_ARG:-} \
       $HELM_DRY_RUN $WAIT_ARG $PULL_POLICY_ARG $DEP_UPDATE_ARG $FIPS_ARG $VERSION_ARG ${HELM_ARGS:-}
  set +x
fi

$KUBECTL get pods -n "$K8S_NAMESPACE" -o wide
