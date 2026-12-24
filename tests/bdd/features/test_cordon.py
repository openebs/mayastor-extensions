"""Cordon feature tests."""

import json
import logging
import platform

import common
import pytest
from common import dsp, k8s_deployer, kubectl_mayastor
from common.helm import ChartSource, HelmReleaseClient
from kubernetes import client, config
from kubernetes.client.rest import ApiException
from pytest_bdd import given, parsers, scenario, then, when
from retrying import retry

logger = logging.getLogger(__name__)
helm = HelmReleaseClient()

CORDON_LABEL = "bdd-cordon"
STORAGE_CLASS = "mayastor-cordon"
# The DiskPool version used by the 2.8.0 chart
DSP_VERSION = "v1beta2"
SORT_PANIC = "does not correctly implement a total order"

# The sizes, in MiB, of the pools of each node, in order of creation.
# Agent-core prefers pools with fewer replicas and more free space. With these sizes, after 9 volumes, it prefers an
# empty small pool to a medium one with 1 replica, that one to a large one with 2 replicas, and that one to the empty
# small one. With more than 20 pools, sorting such a contradiction may panic, depending on the order of the pools.
# In this order it always does. Both nodes have the same pools, as agent-core may list either node first.
POOL_SIZES = 2 * [100, 100, 100, 100, 400, 600]
MAX_VOLUMES = 20


@pytest.mark.skipif(
    platform.machine() in ("aarch64", "arm64"),
    reason="the 2.8.0 chart has no arm64 images",
)
@scenario(
    "cordon.feature",
    "Cordoning a node when there are too many pools to sort",
)
def test_cordoning_a_node_when_there_are_too_many_pools_to_sort():
    """Cordoning a node when there are too many pools to sort."""


@given("a 2-worker node kind kubernetes cluster")
def _():
    """a 2-worker node kind kubernetes cluster."""
    k8s_deployer.start(["--workers", "2", "--label"])
    config.load_kube_config()
    yield
    k8s_deployer.stop()


@given(parsers.parse("the mayastor {version} helm chart is installed"))
def _(version):
    """the mayastor 2.8.0 helm chart is installed."""
    uninstall_mayastor()
    helm.install_mayastor(ChartSource.HOSTED, version=version)
    yield
    # Don't leave it for the next test, as the CSI provisioner keeps on retrying the failed PVCs even once deleted
    uninstall_mayastor()


@given(
    "all io-engine nodes shall be listed by kubectl-mayastor", target_fixture="nodes"
)
def _():
    """all io-engine nodes shall be listed by kubectl-mayastor."""
    return [node["id"] for node in get_wait_rest_nodes()]


@given("12 DiskPools of different sizes are created on each node")
def _(nodes):
    """12 DiskPools of different sizes are created on each node."""
    pools = {
        f"{node}-{i}": (node, size)
        for node in nodes
        for i, size in enumerate(POOL_SIZES)
    }
    for name, (node, size) in pools.items():
        node_exec(node, ["truncate", "-s", f"{size}MiB", disk_path(name)])
        dsp.create(dsp=name, disk=disk_path(name), node=node, version=DSP_VERSION)
        # One at a time, as agent-core keeps them in order of creation
        wait_dsp_online(name)
    yield
    for name in pools:
        dsp.delete(name, version=DSP_VERSION)
    for name, (node, _) in pools.items():
        wait_dsp_deleted(name)
        node_exec(node, ["rm", disk_path(name)])


@pytest.fixture
def provision_pvc():
    """Provisions 1-replica PVCs, which are deleted at the end of the test."""
    client.StorageV1Api().create_storage_class(
        body=client.V1StorageClass(
            metadata=client.V1ObjectMeta(name=STORAGE_CLASS),
            provisioner="io.openebs.csi-mayastor",
            volume_binding_mode="Immediate",
            parameters={"repl": "1"},
        )
    )
    core_v1 = client.CoreV1Api()
    pvcs = []

    def provision():
        """Creates a PVC and returns why it failed to be provisioned, or None if it is bound."""
        pvc = core_v1.create_namespaced_persistent_volume_claim(
            namespace="default",
            body=client.V1PersistentVolumeClaim(
                metadata=client.V1ObjectMeta(name=f"cordon-{len(pvcs) + 1}"),
                spec=client.V1PersistentVolumeClaimSpec(
                    access_modes=["ReadWriteOnce"],
                    resources=client.V1ResourceRequirements(
                        requests={"storage": "10Mi"}
                    ),
                    volume_mode="Block",
                    storage_class_name=STORAGE_CLASS,
                ),
            ),
        )
        pvcs.append(pvc)
        failure = wait_pvc_provisioned(pvc)
        logger.info(f"PVC {pvc.metadata.name}: {failure or 'Bound'}")
        return failure

    yield provision
    for pvc in pvcs:
        core_v1.delete_namespaced_persistent_volume_claim(
            name=pvc.metadata.name, namespace="default"
        )
    wait_pvs_deleted(pvcs)
    client.StorageV1Api().delete_storage_class(name=STORAGE_CLASS)


@when(
    "PVCs are created until one fails because agent-core panicked when sorting the pools"
)
def _(provision_pvc):
    """PVCs are created until one fails because agent-core panicked when sorting the pools."""
    for _ in range(MAX_VOLUMES):
        failure = provision_pvc()
        if failure:
            assert SORT_PANIC in failure
            return
    pytest.fail(f"Created {MAX_VOLUMES} volumes without a failure")


@then("new PVCs shall fail in the same way")
def _(provision_pvc):
    """new PVCs shall fail in the same way."""
    for _ in range(3):
        failure = provision_pvc()
        assert failure and SORT_PANIC in failure


@when("a node is cordoned by kubectl-mayastor")
def _(nodes):
    """a node is cordoned by kubectl-mayastor."""
    kubectl_mayastor.run(["cordon", "node", nodes[0], CORDON_LABEL], log_run=True)
    yield
    kubectl_mayastor.run(["uncordon", "node", nodes[0], CORDON_LABEL], log_run=True)


@then("new PVCs shall become bound")
def _(provision_pvc):
    """new PVCs shall become bound."""
    for _ in range(3):
        assert provision_pvc() is None


def disk_path(pool):
    return f"/var/local/mayastor/io-engine/{pool}.img"


def node_exec(node, command):
    # The nodes are containers named after the k8s nodes
    common.run("docker", ["exec", node] + command, absolute=True)


def uninstall_mayastor():
    if json.loads(helm.get_deployed("mayastor")):
        helm.uninstall_mayastor()
    # The DiskPool CRD outlives the chart, and an older chart can't use a newer CRD
    common.run(
        "kubectl",
        [
            "delete",
            "crd",
            "diskpools.openebs.io",
            "--ignore-not-found",
            "--timeout=60s",
        ],
        absolute=True,
    )


@retry(
    stop_max_attempt_number=200,
    wait_fixed=100,
)
def wait_pvc_provisioned(pvc):
    """Waits until the PVC is either bound, or has failed to be provisioned and then returns why."""
    core_v1 = client.CoreV1Api()
    name = pvc.metadata.name
    pvc = core_v1.read_namespaced_persistent_volume_claim(name, "default")
    if pvc.status.phase == "Bound":
        return None
    failures = core_v1.list_namespaced_event(
        "default",
        field_selector=f"involvedObject.uid={pvc.metadata.uid},reason=ProvisioningFailed",
    ).items
    assert failures, f"PVC {name} not provisioned yet"
    return failures[0].message


@retry(
    stop_max_attempt_number=200,
    wait_fixed=200,
)
def wait_pvs_deleted(pvcs):
    pvs = {pv.metadata.name for pv in client.CoreV1Api().list_persistent_volume().items}
    left = pvs & {f"pvc-{pvc.metadata.uid}" for pvc in pvcs}
    assert not left, f"PVs {left} not deleted yet"


@retry(
    stop_max_attempt_number=200,
    wait_fixed=100,
)
def wait_dsp_online(name):
    cr = dsp.get(name, version=DSP_VERSION)
    assert cr["status"]["pool_status"] == "Online", f"cr: {cr}"


@retry(
    stop_max_attempt_number=300,
    wait_fixed=200,
)
def wait_dsp_deleted(name):
    try:
        dsp.get(name, version=DSP_VERSION)
        raise Exception(f"DSP {name} not deleted yet")
    except ApiException as e:
        if e.status != 404:
            raise e


@retry(
    stop_max_attempt_number=60,
    wait_fixed=1000,
)
def get_wait_rest_nodes():
    nodes = json.loads(kubectl_mayastor.run(["get", "nodes", "-o=json"], log_run=True))
    assert len(nodes) == 2, f"Expected 2 nodes: {nodes}"
    assert all(node["state"]["status"] == "Online" for node in nodes)
    return nodes
