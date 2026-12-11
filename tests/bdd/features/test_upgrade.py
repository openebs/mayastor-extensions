"""Upgrade feature tests."""

import json
import logging
import os
import platform

import common
import pytest
from common import k8s_deployer
from common.environment import get_env
from common.helm import ChartSource, HelmReleaseClient, latest_chart_so_far
from common.kubectl_mayastor import upgrade_vnext
from common.repo import run_script
from kubernetes import client, config
from pytest_bdd import given, scenario, then, when
from retrying import retry

logger = logging.getLogger(__name__)

helm = HelmReleaseClient()


# The upgrade starts from the latest released chart, and no release so far ships
# arm64 images, so there is nothing to upgrade from on an arm64 host. Drop this
# once a release with arm64 images is out.
@pytest.mark.skipif(
    platform.machine() in ("aarch64", "arm64"),
    reason="no released chart has arm64 images to upgrade from",
)
@scenario("upgrade.feature", "Upgrading to the local chart as v-next")
def test_upgrade_to_vnext():
    """Upgrading to the local chart as v-next."""


@pytest.mark.skipif(
    platform.machine() in ("aarch64", "arm64"),
    reason="no released chart has arm64 images to upgrade from",
)
@scenario("upgrade.feature", "Waiting for an unavailable deployment during upgrade")
def test_upgrade_waits_for_deployment_readiness():
    """The upgrade must wait for an unavailable deployment to recover."""


@pytest.fixture
def csi_provisioner():
    config.load_kube_config()
    apps = client.AppsV1Api()
    deployments = apps.list_namespaced_deployment(
        "mayastor", label_selector="app=csi-controller"
    )
    assert len(deployments.items) == 1
    deployment = deployments.items[0]
    image = next(
        container.image
        for container in deployment.spec.template.spec.containers
        if container.name == "csi-provisioner"
    )
    name = deployment.metadata.name
    yield name, image
    # Also restore the deployment when an assertion fails, and stop Job retries.
    restore_provisioner_image(name, image)
    common.run(
        "kubectl",
        ["delete", "jobs", "-n=mayastor", "-l=app=upgrade", "--wait=true"],
        absolute=True,
    )


def restore_provisioner_image(name, image):
    client.AppsV1Api().patch_namespaced_deployment(
        name,
        "mayastor",
        {
            "spec": {
                "template": {
                    "spec": {
                        "containers": [{"name": "csi-provisioner", "image": image}]
                    }
                }
            }
        },
    )


@when("an upgrade with an unavailable CSI provisioner image is issued")
def upgrade_with_unavailable_image(csi_provisioner):
    common.kubectl_mayastor.run(
        [
            "upgrade",
            "--allow-unstable",
            "--skip-data-plane-restart",
            "--set=csi.image.provisionerTag=readiness-test-does-not-exist",
            f"--registry={common.upgrade_registry()}",
            f"--repo-namespace={common.upgrade_namespace()}",
        ],
        log_run=True,
    )


@then("the upgrade should wait until the CSI provisioner image is restored")
def upgrade_waits_for_readiness(csi_provisioner):
    batch = client.BatchV1Api()
    core = client.CoreV1Api()

    @retry(stop_max_attempt_number=90, wait_fixed=2000)
    def image_pull_has_failed():
        pods = core.list_namespaced_pod("mayastor", label_selector="app=csi-controller")
        assert any(
            container.image.endswith(":readiness-test-does-not-exist")
            and status.state.waiting
            and status.state.waiting.reason in ("ErrImagePull", "ImagePullBackOff")
            for pod in pods.items
            for container in pod.spec.containers
            for status in (pod.status.container_statuses or [])
            if status.name == container.name
        ), "Expected an image-pull failure for the CSI provisioner"

    image_pull_has_failed()
    jobs = batch.list_namespaced_job("mayastor", label_selector="app=upgrade")
    assert len(jobs.items) == 1, "Expected one upgrade Job"
    job = jobs.items[0]
    assert not job.status.succeeded, "Upgrade succeeded with an unavailable image"
    metadata = helm.get_metadata_mayastor()
    assert metadata["status"] == "pending-upgrade", metadata

    # Release the readiness barrier instead of waiting for the 15-minute timeout.
    restore_provisioner_image(*csi_provisioner)

    @retry(stop_max_attempt_number=150, wait_fixed=2000)
    def upgrade_has_completed():
        updated = batch.read_namespaced_job(job.metadata.name, "mayastor")
        assert updated.metadata.uid == job.metadata.uid
        assert updated.status.succeeded == 1
        metadata = helm.get_metadata_mayastor()
        assert metadata["status"] == "deployed", metadata
        deployment = client.AppsV1Api().read_namespaced_deployment(
            csi_provisioner[0], "mayastor"
        )
        assert deployment.status.observed_generation >= deployment.metadata.generation
        assert deployment.status.updated_replicas == deployment.spec.replicas
        assert deployment.status.available_replicas == deployment.spec.replicas

    upgrade_has_completed()


@given("a 2-worker node kind kubernetes cluster")
def _():
    """a 2-worker node kind kubernetes cluster."""
    k8s_deployer.start(["--workers", "2", "--label"])
    yield
    k8s_deployer.stop()


@given("the latest mayastor helm chart is installed")
def the_latest_mayastor_is_installed(latest_chart_version):
    """the latest mayastor helm chart is installed."""
    helm.install_mayastor(ChartSource.HOSTED, version=latest_chart_version)


@given("all io-engine nodes shall be listed by kubectl-mayastor")
def all_io_engine_nodes_shall_be_listed(latest_chart_version):
    """all io-engine nodes shall be listed by kubectl-mayastor."""
    wait_rest_nodes_version(latest_chart_version)


@given("a v-next chart is prepared")
def _():
    """a v-next chart is prepared."""
    if common.chart_vnext_skip():
        return
    # todo: fork once build system supports alternate chart path
    #  common.run("./scripts/python/upgrade-test-helper.sh", ["--fork", "--tag"])


@given("the images and plugin are built for v-next")
def _():
    """the images and plugin are built for v-next."""
    if common.chart_vnext_skip():
        return
    chart = os.path.join(common.root_dir(), "./chart")
    common.run(
        "./scripts/python/upgrade-test-helper.sh",
        ["--build", "--chart-tag", "--chart", chart],
    )


@given("the images are loadable from the cluster")
def _():
    """the images are loadable from the cluster."""
    if common.chart_vnext_skip():
        return
    common.run("./scripts/python/upgrade-test-helper.sh", ["--load"])


@when("a kubectl mayastor upgrade command is issued")
def a_kubectl_mayastor_upgrade_command_is_issued():
    """a kubectl mayastor upgrade command is issued."""
    upgrade_vnext()


@then(
    "eventually the installed chart should be upgraded to the kubectl mayastor plugin's version"
)
def eventually_the_installed_chart_should_be_upgraded_to_the_kubectl_mayastor_plugins_version(
    latest_chart_version,
):
    """the installed chart should be upgraded to the kubectl mayastor plugin's version."""

    upgrade_target_version = get_env("UPGRADE_TARGET_VERSION")
    if upgrade_target_version is None:
        upgrade_target_version = run_script("scripts/python/generate-test-tag.sh")
    upgrade_target_version = upgrade_target_version.lstrip("v")
    logger.info(f"Value of upgrade_target_version={upgrade_target_version}")

    def log_it():
        log = (pytest.attempts % 10) == 0
        pytest.attempts += 1
        return log

    @retry(
        stop_max_attempt_number=60,
        wait_fixed=2000,
    )
    def helm_upgrade_succeeded():
        log = log_it()
        if log:
            logger.info("Checking if helm upgrade succeeded...")
        metadata = helm.get_metadata_mayastor()
        if log:
            logger.info(f"helm get metadata output={metadata}")
        if metadata:
            assert metadata["version"] == upgrade_target_version
            return
        raise ValueError("helm get metadata returned a None")

    @retry(
        stop_max_attempt_number=600,
        wait_fixed=2000,
    )
    def data_plane_upgrade_succeeded(not_target_tag):
        log = log_it()
        if log:
            logger.info("Checking if data-plane upgrade succeeded...")
        config.load_kube_config()
        v1 = client.CoreV1Api()
        label_selector = "app=io-engine"
        pods = v1.list_namespaced_pod(
            namespace="mayastor", label_selector=label_selector
        )
        io_engines = list(
            filter(
                lambda pod: any(
                    container.name == "io-engine" for container in pod.spec.containers
                ),
                pods.items,
            )
        )
        if len(io_engines) == 0:
            return

        all_done = True
        for pod in io_engines:
            for i, container in enumerate(pod.spec.containers):
                if container.name == "io-engine":
                    # Not straightforward to know which version to expect here, so let's check that
                    # the version is not the latest instead?
                    if container.image.endswith(f":v{not_target_tag.strip('v')}"):
                        all_done = False
                    if log:
                        logger.info(
                            f"pod.metadata.name={pod.metadata.name}, pod.spec.containers[{i}].image={container.image}"
                        )
                    break
        assert all_done is True

        nodes = client.CoreV1Api().list_node(
            label_selector="openebs.io/engine=mayastor"
        )

        assert len(nodes.items) == len(io_engines)

    pytest.attempts = 0
    helm_upgrade_succeeded()
    pytest.attempts = 0

    data_plane_upgrade_succeeded(latest_chart_version)

    # Not straightforward to know which version to expect here, so let's check that
    # the version is not the latest instead?
    wait_rest_nodes_version(latest_chart_version, match=False)


@pytest.fixture(scope="module")
def latest_chart_version():
    yield latest_chart_so_far()


@retry(
    stop_max_attempt_number=60,
    wait_fixed=1000,
)
def wait_rest_nodes_version(version, match=True):
    config.load_kube_config()
    nodes = client.CoreV1Api().list_node(label_selector="openebs.io/engine=mayastor")
    k8s_nodes = len(nodes.items)

    rest_nodes = json.loads(
        common.kubectl_mayastor.run(["get", "nodes", "-o=json"], log_run=True)
    )
    rest_io_engines = len(rest_nodes)
    logger.info(f"Mayastor Nodes: {rest_nodes}")

    assert (
        k8s_nodes == rest_io_engines
    ), f"Found {k8s_nodes} k8s nodes with the io-engine label, but only {rest_io_engines} nodes from kubectl-mayastor"

    assert all(
        node["spec"]["version"] == node["state"]["version"] for node in rest_nodes
    )

    version_stripped = version.strip("v")
    if match:
        all_on_version = all(
            node["spec"]["version"].strip("v") == version_stripped
            for node in rest_nodes
        )
        assert all_on_version, f"Not all nodes on the version v{version_stripped}"
    else:
        all_not_on_version = all(
            node["spec"]["version"].strip("v") != version_stripped
            for node in rest_nodes
        )
        assert (
            all_not_on_version
        ), f"Some of the nodes are still on the version v{version_stripped}"
