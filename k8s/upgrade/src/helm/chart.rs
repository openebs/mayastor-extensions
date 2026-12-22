use crate::common::error::{ReadingFile, U8VectorToString, YamlParseFromFile, YamlParseFromSlice};
use k8s_openapi::api::core::v1::{Container, EnvVar, Probe, Volume, VolumeMount};
use semver::Version;
use serde::{Deserialize, Serialize};
use snafu::ResultExt;
use std::{fs::read, path::Path, str};

/// This struct is used to deserialize helm charts' Chart.yaml file.
#[derive(Deserialize)]
pub struct Chart {
    /// This is the name of the helm chart.
    name: String,
    /// This is the version of the helm chart.
    version: Version,
}

impl Chart {
    /// This is a getter for the helm chart name.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// This is a getter for the helm chart version.
    pub fn version(&self) -> &Version {
        &self.version
    }
}

/// This is a set of tools for types whose instances are created
/// by deserializing a helm chart's values.yaml files.
pub trait HelmValuesCollection {
    /// This is a getter for state of the 'ha' feature (enabled/disabled).
    fn ha_is_enabled(&self) -> bool;
    /// This is a getter for the partial-rebuild toggle value.
    fn partial_rebuild_is_enabled(&self) -> bool;

    fn mayastor_is_enabled(&self) -> bool;
}

/// UmbrellaValues is used to deserialize the helm values.yaml for the Umbrella chart. The Core
/// chart is a sub-chart for the Umbrella chart, so the Core chart values structure is embedded
/// into the UmbrellaValues structure.
#[derive(Deserialize)]
pub struct UmbrellaValues {
    #[serde(rename(deserialize = "mayastor"))]
    core: CoreValues,
    #[serde(default)]
    engines: UmbrellaEngines,
}

#[derive(Default, Deserialize)]
pub(crate) struct UmbrellaEngines {
    replicated: UmbrellaEnginesReplicated,
}

#[derive(Default, Deserialize)]
pub(crate) struct UmbrellaEnginesReplicated {
    mayastor: UmbrellaEnginesReplicatedMayastor,
}

#[derive(Default, Deserialize)]
pub(crate) struct UmbrellaEnginesReplicatedMayastor {
    enabled: bool,
}

impl TryFrom<&[u8]> for UmbrellaValues {
    type Error = crate::common::error::Error;

    fn try_from(buf: &[u8]) -> Result<Self, Self::Error> {
        serde_yaml::from_slice(buf).context(YamlParseFromSlice {
            input_yaml: str::from_utf8(buf).context(U8VectorToString)?.to_string(),
        })
    }
}

impl HelmValuesCollection for UmbrellaValues {
    fn ha_is_enabled(&self) -> bool {
        self.core.ha_is_enabled()
    }

    fn partial_rebuild_is_enabled(&self) -> bool {
        self.core.partial_rebuild_is_enabled()
    }

    fn mayastor_is_enabled(&self) -> bool {
        self.engines.replicated.mayastor.enabled || self.core.enabled
    }
}

/// This is used to deserialize the values.yaml of the Core chart.
#[derive(Deserialize)]
pub(crate) struct CoreValues {
    #[serde(default)]
    enabled: bool,
    /// This contains values for all the agents.
    agents: Agents,
    /// This contains values for all the base components.
    base: Base,
    /// This contains values for all of the Etcd components,
    etcd: Etcd,
    /// This is the yaml object which contains values for the container image registry, repository,
    /// tag, etc.
    image: Image,
    /// This is the yaml object which contains the configuration for the io-engine DaemonSet.
    io_engine: IoEngine,
    /// This toggles installation of eventing components.
    #[serde(default)]
    eventing: Eventing,
    /// This contains Kubernetes CSI sidecar container image details.
    csi: Csi,
    /// The contains the values for the jaegertracing/jaeger-operator chart.
    #[serde(default, rename(deserialize = "jaeger-operator"))]
    jaeger_operator: JaegerOperator,
    /// This contains the sub-chart values for the grafana/alloy helm chart.
    #[serde(default)]
    alloy: Alloy,
    /// This contains loki-stack details.
    #[serde(default, rename(deserialize = "loki-stack"))]
    loki_stack: LokiStack,
    /// This contains the sub-chart values for the grafana/loki helm chart. This, and the minio
    /// objects nested in it, are Options so that a null value deserializes. Helm keeps a
    /// user-provided null for a key which the chart doesn't have, e.g. 'loki' in older charts,
    /// which have 'loki-stack' instead.
    loki: Option<LokiChart>,
    /// This contains the sub-chart values for the nats helm chart. This is an Option so that a
    /// null value deserializes, like it does for the 'loki' object.
    nats: Option<Nats>,
    /// This contains the sub-chart values for the hostpath provisioner's helm chart.
    #[serde(default, rename(deserialize = "localpv-provisioner"))]
    localpv_provisioner: LocalpvProvisioner,
    #[serde(default, rename(deserialize = "preUpgradeHook"))]
    pre_upgrade_hook: PreUpgradeHook,
}

impl TryFrom<&Path> for CoreValues {
    type Error = crate::common::error::Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let buf = read(path).context(ReadingFile {
            filepath: path.to_path_buf(),
        })?;

        serde_yaml::from_slice(buf.as_slice()).context(YamlParseFromFile {
            filepath: path.to_path_buf(),
        })
    }
}

impl TryFrom<&[u8]> for CoreValues {
    type Error = crate::common::error::Error;

    fn try_from(buf: &[u8]) -> Result<Self, Self::Error> {
        serde_yaml::from_slice(buf).context(YamlParseFromSlice {
            input_yaml: str::from_utf8(buf).context(U8VectorToString)?.to_string(),
        })
    }
}

impl HelmValuesCollection for CoreValues {
    fn ha_is_enabled(&self) -> bool {
        self.agents.ha_is_enabled()
    }

    fn partial_rebuild_is_enabled(&self) -> bool {
        self.agents.partial_rebuild_is_enabled()
    }

    fn mayastor_is_enabled(&self) -> bool {
        true
    }
}

impl CoreValues {
    /// This is a getter for the container image tag of the Core chart.
    pub(crate) fn image_tag(&self) -> &str {
        self.image.tag()
    }

    /// This is a getter for the control-plane repoTag image tag set on a helm chart.
    pub(crate) fn control_plane_repotag(&self) -> &str {
        self.image.control_plane_repotag()
    }

    /// This is a getter for the data-plane repoTag image tag set on a helm chart.
    pub(crate) fn data_plane_repotag(&self) -> &str {
        self.image.data_plane_repotag()
    }

    /// This is a getter for the extensions repoTag image tag set on a helm chart.
    pub(crate) fn extensions_repotag(&self) -> &str {
        self.image.extensions_repotag()
    }

    /// This is a getter for the io-engine DaemonSet Pods' logLevel.
    pub(crate) fn io_engine_log_level(&self) -> &str {
        self.io_engine.log_level()
    }

    /// This is a getter for the eventing installation enable/disable state.
    pub(crate) fn eventing_enabled(&self) -> bool {
        self.eventing.enabled()
    }

    /// This is a getter for the init containers of the eventing-aggregator.
    pub(crate) fn eventing_aggregator_init_containers(&self) -> &[Container] {
        self.eventing.aggregator_init_containers()
    }

    /// This is a getter for the sig-storage/csi-provisioner image tag.
    pub(crate) fn csi_provisioner_image_tag(&self) -> &str {
        self.csi.provisioner_image_tag()
    }

    /// This is a getter for the sig-storage/csi-attacher image tag.
    pub(crate) fn csi_attacher_image_tag(&self) -> &str {
        self.csi.attacher_image_tag()
    }

    /// This is a getter for the sig-storage/csi-snapshotter image tag.
    pub(crate) fn csi_snapshotter_image_tag(&self) -> &str {
        self.csi.snapshotter_image_tag()
    }

    /// This is a getter for the sig-storage/snapshot-controller image tag.
    pub(crate) fn csi_snapshot_controller_image_tag(&self) -> &str {
        self.csi.snapshot_controller_image_tag()
    }

    /// This is a getter for the sig-storage/csi-node-driver-registrar image tag.
    pub(crate) fn csi_node_driver_registrar_image_tag(&self) -> &str {
        self.csi.node_driver_registrar_image_tag()
    }

    /// This is a getter for the sig-storage/csi-resizer image tag.
    pub(crate) fn csi_resizer_image_tag(&self) -> &str {
        self.csi.resizer_image_tag()
    }

    /// This is a getter for the CSI node's NVMe io_timeout.
    pub(crate) fn csi_node_nvme_io_timeout(&self) -> &str {
        self.csi.node_nvme_io_timeout()
    }

    pub(crate) fn csi_node_init_containers(&self) -> &[Container] {
        self.csi.csi_node_init_containers()
    }

    /// This returns the value of the removed key for CSI socket mount path.
    pub(crate) fn deprecated_node_csi_mount_path(&self) -> &str {
        self.csi.deprecated_node_csi_mount_path()
    }

    /// This is a getter for the alloy container's data directory, which is the value of
    /// its '--storage.path' argument. The loki.write component's write-ahead log is written
    /// to a sub-directory of this path.
    pub(crate) fn alloy_storage_path(&self) -> &str {
        self.alloy.storage_path()
    }

    /// This is a getter for the alloy configuration, which is a helm template.
    pub(crate) fn alloy_config_map_content(&self) -> &str {
        self.alloy.config_map_content()
    }

    /// This is a getter for the volumeMounts which are added to the alloy container, over
    /// and above the ones which the alloy helm chart adds based on its own toggles.
    pub(crate) fn alloy_extra_mounts(&self) -> &[VolumeMount] {
        self.alloy.extra_mounts()
    }

    /// This is a getter for the volumes which are added to the alloy controller's Pods, over
    /// and above the ones which the alloy helm chart adds based on its own toggles.
    pub(crate) fn alloy_controller_extra_volumes(&self) -> &[Volume] {
        self.alloy.controller_extra_volumes()
    }

    /// This is a getter for the environment variables which are added to the alloy
    /// container, over and above the ones which the alloy helm chart adds by itself.
    pub(crate) fn alloy_extra_env(&self) -> &[EnvVar] {
        self.alloy.extra_env()
    }

    /// This is a getter for the grafana/loki container image tag.
    pub(crate) fn loki_stack_loki_image_tag(&self) -> &str {
        self.loki_stack.loki_image_tag()
    }

    pub(crate) fn loki_stack_loki_init_containers(&self) -> &[Container] {
        self.loki_stack.loki_init_containers()
    }

    /// This is a getter for the promtail scrapeConfigs.
    pub(crate) fn loki_stack_promtail_scrape_configs(&self) -> &str {
        self.loki_stack.promtail_scrape_configs()
    }

    /// This returns the value of 'promtail.config.file'.
    pub(crate) fn loki_stack_promtail_config_file(&self) -> &str {
        self.loki_stack.promtail_config_file()
    }

    /// This returns the value of the deprecated promtail helm chart field 'config.lokiAddress'.
    pub(crate) fn loki_stack_promtail_loki_address(&self) -> &str {
        self.loki_stack.deprecated_promtail_loki_address()
    }

    /// This returns the config.snippets.extraClientConfigs from the promtail helm chart v3.11.0.
    pub(crate) fn promtail_extra_client_configs(&self) -> &str {
        self.loki_stack.deprecated_promtail_extra_client_configs()
    }

    /// This returns the initContainers array from the promtail chart v6.13.1.
    pub(crate) fn promtail_init_container(&self) -> Vec<Container> {
        self.loki_stack.promtail_init_container()
    }

    /// This returns the readinessProbe HTTP Get path from the promtail chart v6.13.1.
    pub(crate) fn promtail_readiness_probe_http_get_path(&self) -> String {
        self.loki_stack.promtail_readiness_probe_http_get_path()
    }

    /// This returns the image tag from the filebeat helm chart. Filebeat is a part of the
    /// loki-stack chart.
    pub(crate) fn filebeat_image_tag(&self) -> &str {
        self.loki_stack.filebeat_image_tag()
    }

    /// This returns the image tag from the logstash helm chart. Logstash is a part of the
    /// loki-stack chart.
    pub(crate) fn logstash_image_tag(&self) -> &str {
        self.loki_stack.logstash_image_tag()
    }

    /// This returns the image tag for the curlimages/curl container.
    pub(crate) fn grafana_download_dashboards_image_tag(&self) -> &str {
        self.loki_stack.grafana_download_dashboards_image_tag()
    }

    /// This returns the image tag for the grafana/grafana container.
    pub(crate) fn grafana_image_tag(&self) -> &str {
        self.loki_stack.grafana_image_tag()
    }

    /// This returns the image tag for the kiwigrid/k8s-sidecar container.
    pub(crate) fn grafana_sidecar_image_tag(&self) -> &str {
        self.loki_stack.grafana_sidecar_image_tag()
    }

    /// This is a getter for the container image tag of the hostpath localpv provisioner.
    pub(crate) fn localpv_provisioner_image_tag(&self) -> &str {
        self.localpv_provisioner.provisioner_image_tag()
    }

    /// This is a getter for the image tag of the localpv helper container.
    pub(crate) fn localpv_helper_image_tag(&self) -> &str {
        self.localpv_provisioner.helper_image_tag()
    }

    /// This is a getter for the prometheus/alertmanager container's image tag.
    pub(crate) fn prometheus_alertmanager_image_tag(&self) -> &str {
        self.loki_stack.prometheus_alertmanager_image_tag()
    }

    /// This is a getter for the prometheus/node-exporter container's image tag.
    pub(crate) fn prometheus_node_exporter_image_tag(&self) -> &str {
        self.loki_stack.prometheus_node_exporter_image_tag()
    }

    /// This is a getter for the prom/pushgateway container's image tag.
    pub(crate) fn prometheus_pushgateway_image_tag(&self) -> &str {
        self.loki_stack.prometheus_pushgateway_image_tag()
    }

    /// This is a getter for the prometheus/prometheus container's image tag.
    pub(crate) fn prometheus_server_image_tag(&self) -> &str {
        self.loki_stack.prometheus_server_image_tag()
    }

    /// This is the value of the deprecated key for log silence configuration.
    pub(crate) fn deprecated_log_silence_level(&self) -> &str {
        self.base.deprecated_log_silence_level()
    }

    /// This is the array of containers associated with core initContainers.
    pub(crate) fn base_init_core_containers(&self) -> &[Container] {
        self.base.init_core_containers()
    }

    /// This is the array of containers associated with ha node initContainers.
    pub(crate) fn base_init_ha_node_containers(&self) -> &[Container] {
        self.base.init_ha_node_containers()
    }

    /// This is the array of containers associated with rest api initContainer.
    pub(crate) fn base_init_rest_container(&self) -> &[Container] {
        self.base.init_rest_container()
    }

    /// This is the array of containers associated with default initContainers.
    pub(crate) fn base_init_containers(&self) -> &[Container] {
        self.base.init_containers()
    }

    /// This returns the image object from the .initContainers yaml key.
    pub(crate) fn base_init_containers_image(&self) -> Option<&InitContainersImage> {
        self.base.init_containers_image()
    }

    /// This is the array of containers associated with jaeger agent initContainers.
    pub(crate) fn base_jaeger_agent_init_container(&self) -> &[Container] {
        self.base.jaeger_agent_init_container()
    }

    /// This is the array of containers associated with jaeger collector initContainers.
    pub(crate) fn base_jaeger_collector_init_container(&self) -> &[Container] {
        self.base.jaeger_collector_init_container()
    }

    /// Retrieves the image tag of the Jaeger operator.
    /// Useful when updating the Jaeger operator dependency chart to ensure the new chart uses the updated image tag.
    pub(crate) fn jaeger_operator_image_tag(&self) -> &str {
        self.jaeger_operator.image_tag()
    }

    /// Return the value of etcd.client.secureTransport (as seen on etcd chart v8.6.0).
    pub(crate) fn etcd_deprecated_client_secure_transport(&self) -> Option<bool> {
        self.etcd.deprecated_client_secure_transport()
    }

    /// Return the value of etcd.peer.secureTransport (as seen on etcd chart v8.6.0).
    pub(crate) fn etcd_deprecated_peer_secure_transport(&self) -> Option<bool> {
        self.etcd.deprecated_peer_secure_transport()
    }

    /// Returns the value of .etcd.autoCompactionRetention.
    pub(crate) fn etcd_auto_compaction_retention(&self) -> Option<&str> {
        self.etcd.auto_compaction_retention()
    }

    /// Returns the value of .etcd.debug (as seen on etcd chart v8.6.0).
    pub(crate) fn etcd_deprecated_debug_logs(&self) -> Option<bool> {
        self.etcd.deprecated_debug_logs()
    }

    /// Returns the value of .etcd.service.port (as seen etcd chart v8.6.0).
    pub(crate) fn etcd_service_deprecated_port(&self) -> Option<i64> {
        self.etcd.deprecated_port()
    }

    /// Returns the value of .etcd.service.nodePorts.clientPort (as seen etcd chart v8.6.0).
    pub(crate) fn etcd_deprecated_client_node_port(&self) -> Option<i64> {
        self.etcd.deprecated_client_node_port()
    }

    /// Returns the value of .etcd.service.nodePorts.peerPort (as seen etcd chart v8.6.0).
    pub(crate) fn etcd_deprecated_peer_node_port(&self) -> Option<&str> {
        self.etcd.deprecated_peer_node_port()
    }

    /// Returns the image tag of the etcd container.
    pub(crate) fn etcd_image_tag(&self) -> &str {
        self.etcd.image_tag()
    }

    /// Returns the image repository of the etcd container.
    pub(crate) fn etcd_image_repo(&self) -> &str {
        self.etcd.image_repository()
    }

    pub(crate) fn etcd_vol_permissions_image_tag(&self) -> &str {
        self.etcd.vol_permissions_image_tag()
    }

    pub(crate) fn etcd_vol_permissions_image_repo(&self) -> &str {
        self.etcd.vol_permissions_image_repo()
    }

    /// Returns the image tag of the etcd container.
    pub(crate) fn pre_upgrade_hook_image_tag(&self) -> &str {
        self.pre_upgrade_hook.image_tag()
    }

    /// Returns the image repository of the etcd container.
    pub(crate) fn pre_upgrade_hook_image_repo(&self) -> &str {
        self.pre_upgrade_hook.image_repository()
    }

    /// Returns true if these are the values of the 0.x nats helm chart. The 0.x chart keeps the
    /// server's settings in the '.nats.nats' object, which the 2.x chart doesn't have.
    pub(crate) fn nats_chart_is_v0(&self) -> bool {
        self.nats.as_ref().is_some_and(Nats::is_v0)
    }

    /// Returns the values of the nats helm chart, if the values have them.
    pub(crate) fn nats_values(&self) -> Option<&serde_yaml::Value> {
        self.nats.as_ref().map(Nats::values)
    }

    /// Returns the toggle which the 0.x nats chart has for the cluster mode, if it is set.
    pub(crate) fn nats_deprecated_cluster_enabled(&self) -> Option<bool> {
        self.nats.as_ref().and_then(Nats::cluster_enabled)
    }

    /// Returns the replica count which the 0.x nats chart has for the cluster, if it is set.
    pub(crate) fn nats_deprecated_cluster_replicas(&self) -> Option<u64> {
        self.nats.as_ref().and_then(Nats::cluster_replicas)
    }

    /// Returns the image repository of the loki chart's minio container.
    pub(crate) fn loki_minio_image_repo(&self) -> &str {
        self.loki
            .as_ref()
            .map(LokiChart::minio_image_repo)
            .unwrap_or_default()
    }

    /// Returns the image repository of the loki chart's minio client (mc) containers.
    pub(crate) fn loki_minio_mc_image_repo(&self) -> &str {
        self.loki
            .as_ref()
            .map(LokiChart::minio_mc_image_repo)
            .unwrap_or_default()
    }
}

/// This is used to deserialize the yaml object preUpgradeHook.
#[derive(Default, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct PreUpgradeHook {
    image: GenericImage,
}

impl PreUpgradeHook {
    fn image_tag(&self) -> &str {
        self.image.tag()
    }

    fn image_repository(&self) -> &str {
        self.image.repository()
    }
}

/// This is used to deserialize the yaml object etcd.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct Etcd {
    #[serde(rename(deserialize = "client"))]
    deprecated_client: Option<EtcdClient>,
    #[serde(rename(deserialize = "peer"))]
    deprecated_peer: Option<EtcdPeer>,
    auto_compaction_retention: Option<String>,
    #[serde(rename(deserialize = "debug"))]
    deprecated_debug: Option<bool>,
    service: EtcdService,
    image: GenericImage,
    volume_permissions: EtcdVolumePermissions,
}

impl Etcd {
    /// Return the value of the etcd.client.secureTransport key, this key was a part of an older
    /// etcd chart.
    fn deprecated_client_secure_transport(&self) -> Option<bool> {
        self.deprecated_client
            .as_ref()
            .map(EtcdClient::secure_transport)
    }

    /// Return the value of the etcd.peer.secureTransport key, this key was a part of an older
    /// etcd chart.
    fn deprecated_peer_secure_transport(&self) -> Option<bool> {
        self.deprecated_peer
            .as_ref()
            .map(EtcdPeer::secure_transport)
    }

    /// Returns the value of .etcd.autoCompactionRetention.
    fn auto_compaction_retention(&self) -> Option<&str> {
        self.auto_compaction_retention.as_deref()
    }

    /// Returns the value of .etcd.autoCompactionRetention.
    fn deprecated_debug_logs(&self) -> Option<bool> {
        self.deprecated_debug
    }

    /// Returns the value of the client port, as see on an older etcd helm chart.
    fn deprecated_port(&self) -> Option<i64> {
        self.service.deprecated_port()
    }

    fn deprecated_client_node_port(&self) -> Option<i64> {
        self.service.deprecated_client_node_port()
    }

    fn deprecated_peer_node_port(&self) -> Option<&str> {
        self.service.deprecated_peer_node_port()
    }

    fn image_tag(&self) -> &str {
        self.image.tag()
    }

    fn image_repository(&self) -> &str {
        self.image.repository()
    }

    fn vol_permissions_image_tag(&self) -> &str {
        self.volume_permissions.image_tag()
    }

    fn vol_permissions_image_repo(&self) -> &str {
        self.volume_permissions.image_repo()
    }
}

/// This is used to deserialize the yaml object .etcd.volumePermissions.
#[derive(Deserialize)]
struct EtcdVolumePermissions {
    image: GenericImage,
}

impl EtcdVolumePermissions {
    fn image_tag(&self) -> &str {
        self.image.tag()
    }

    fn image_repo(&self) -> &str {
        self.image.repository()
    }
}

/// This is used to deserialize the yaml object etcd.auth.client.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct EtcdClient {
    secure_transport: bool,
}

impl EtcdClient {
    fn secure_transport(&self) -> bool {
        self.secure_transport
    }
}

#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct EtcdPeer {
    secure_transport: bool,
}

impl EtcdPeer {
    fn secure_transport(&self) -> bool {
        self.secure_transport
    }
}

#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct EtcdService {
    #[serde(rename(deserialize = "port"))]
    deprecated_port: Option<i64>,
    node_ports: EtcdServiceNodeports,
}

impl EtcdService {
    fn deprecated_port(&self) -> Option<i64> {
        self.deprecated_port
    }

    fn deprecated_client_node_port(&self) -> Option<i64> {
        self.node_ports.deprecated_client_node_port()
    }

    fn deprecated_peer_node_port(&self) -> Option<&str> {
        self.node_ports.deprecated_peer_node_port()
    }
}

#[derive(Deserialize)]
struct EtcdServiceNodeports {
    #[serde(rename(deserialize = "clientPort"))]
    deprecated_client_port: Option<i64>,
    #[serde(rename(deserialize = "peerPort"))]
    deprecated_peer_port: Option<String>,
}

impl EtcdServiceNodeports {
    fn deprecated_client_node_port(&self) -> Option<i64> {
        self.deprecated_client_port
    }

    fn deprecated_peer_node_port(&self) -> Option<&str> {
        self.deprecated_peer_port.as_deref()
    }
}

/// This is used to deserialize the yaml object agents.
#[derive(Deserialize)]
struct Agents {
    core: Core,
    ha: Ha,
}

impl Agents {
    /// This is a getter for state of the 'ha' feature (enabled/disabled).
    fn ha_is_enabled(&self) -> bool {
        self.ha.enabled()
    }

    /// Returns true if partial rebuild is enabled.
    fn partial_rebuild_is_enabled(&self) -> bool {
        self.core.partial_rebuild_is_enabled()
    }
}

/// This is used to deserialize the yaml object base.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct Base {
    /// This is the older helm value.yaml key for configuring log silence level.
    #[serde(default, rename(deserialize = "logSilenceLevel"))]
    deprecated_log_silence_level: String,
    init_containers: InitContainers,
    init_core_containers: GenericContainers,
    init_ha_node_containers: GenericContainers,
    init_rest_container: InitRestContainer,
    jaeger: Jaeger,
}

impl Base {
    /// This returns the value for the removed base.logSilenceLevel YAML key.
    fn deprecated_log_silence_level(&self) -> &str {
        self.deprecated_log_silence_level.as_str()
    }

    /// This returns the array of kubernetes initContainer objects.
    fn init_containers(&self) -> &[Container] {
        self.init_containers.containers()
    }

    /// This returns the image object from the .initContainers yaml key.
    fn init_containers_image(&self) -> Option<&InitContainersImage> {
        self.init_containers.image()
    }

    /// This returns the array of kubernetes initContainer objects for core.
    fn init_core_containers(&self) -> &[Container] {
        self.init_core_containers.containers()
    }

    /// This returns the array of kubernetes initContainer objects for ha node.
    fn init_ha_node_containers(&self) -> &[Container] {
        self.init_ha_node_containers.containers()
    }

    /// This returns the array of kubernetes initContainer objects for rest.
    fn init_rest_container(&self) -> &[Container] {
        self.init_rest_container.init_container()
    }

    /// This returns the array of kubernetes initContainer objects for jaeger agent.
    fn jaeger_agent_init_container(&self) -> &[Container] {
        self.jaeger.agent_init_container()
    }

    /// This returns the array of kubernetes initContainer objects for jaeger collector.
    fn jaeger_collector_init_container(&self) -> &[Container] {
        self.jaeger.collector_init_container()
    }
}

#[derive(Deserialize)]
struct InitContainers {
    image: Option<InitContainersImage>,
    containers: Vec<Container>,
}

impl InitContainers {
    fn image(&self) -> Option<&InitContainersImage> {
        self.image.as_ref()
    }

    fn containers(&self) -> &[Container] {
        self.containers.as_slice()
    }
}

#[derive(Default, Deserialize)]
pub(crate) struct InitContainersImage {
    name: String,
    tag: String,
}

impl InitContainersImage {
    pub(crate) fn name(&self) -> &str {
        self.name.as_str()
    }
    pub(crate) fn tag(&self) -> &str {
        self.tag.as_str()
    }
}

/// This is used to deserialize the .base.initRestContainer object.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct InitRestContainer {
    init_container: Vec<Container>,
}

impl InitRestContainer {
    fn init_container(&self) -> &[Container] {
        self.init_container.as_slice()
    }
}

/// This is used to deserialize various 'containers' yaml objects.
#[derive(Default, Deserialize)]
struct GenericContainers {
    /// Container config.
    containers: Vec<Container>,
}

impl GenericContainers {
    /// Returns container config.
    fn containers(&self) -> &[Container] {
        self.containers.as_slice()
    }
}

/// This is used to deserialize various 'initContainer' yaml objects.
#[derive(Default, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct GenericInitContainer {
    /// InitContainer config.
    init_container: Vec<Container>,
}

impl GenericInitContainer {
    /// This returns the init containers from the '.initContainer' item.
    fn init_container(&self) -> &[Container] {
        self.init_container.as_slice()
    }
}

/// This is used to deserialize the yaml object 'agents.core'.
#[derive(Deserialize)]
struct Core {
    #[serde(default)]
    rebuild: Rebuild,
}

impl Core {
    /// Returns true if partial rebuild is enabled.
    fn partial_rebuild_is_enabled(&self) -> bool {
        self.rebuild.partial_is_enabled()
    }
}

/// This is used to deserialize the yaml object 'agents.core.rebuild'.
#[derive(Default, Deserialize)]
struct Rebuild {
    partial: RebuildPartial,
}

impl Rebuild {
    /// Returns true if partial rebuild is enabled.
    fn partial_is_enabled(&self) -> bool {
        self.partial.enabled()
    }
}

/// This is used to deserialize the yaml object 'agents.core.rebuild.partial'.
#[derive(Deserialize)]
struct RebuildPartial {
    enabled: bool,
}

impl Default for RebuildPartial {
    /// We've never shipped with partial rebuild set to off. Also for a good while after
    /// the feature was introduced, it was enabled without an option to disable it. So
    /// assuming that partial rebuild is enabled, if the YAML object for Rebuild is missing.
    /// The Rebuild type will be deserialized with a default value if it's absent from the
    /// helm values.
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl RebuildPartial {
    fn enabled(&self) -> bool {
        self.enabled
    }
}

/// This is used to deserialize the yaml object 'agents.ha'.
#[derive(Deserialize)]
struct Ha {
    enabled: bool,
}

impl Ha {
    /// This returns the value of 'ha.enabled' from the values set. Defaults to 'true' is absent
    /// from the yaml.
    fn enabled(&self) -> bool {
        self.enabled
    }
}

/// This is used to deserialize the yaml object "image", which contains details required for pulling
/// container images.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct Image {
    /// The container image tag.
    tag: String,
    /// This contains image tags set based on which PRODUCT repository the microservice originates
    /// from.
    #[serde(default)]
    repo_tags: RepoTags,
}

impl Image {
    /// This is a getter for the container image tag used across the helm chart release.
    fn tag(&self) -> &str {
        self.tag.as_str()
    }

    /// This is a getter for the control-plane repoTag set on a helm chart.
    fn control_plane_repotag(&self) -> &str {
        self.repo_tags.control_plane()
    }

    /// This is a getter for the data-plane repoTag set on a helm chart.
    fn data_plane_repotag(&self) -> &str {
        self.repo_tags.data_plane()
    }

    /// This is a getter for the extensions repoTag set on a helm chart.
    fn extensions_repotag(&self) -> &str {
        self.repo_tags.extensions()
    }
}

/// This contains image tags for PRODUCT components based on the repository for the specific
/// component.
#[derive(Deserialize, Default)]
#[serde(rename_all(deserialize = "camelCase"))]
struct RepoTags {
    /// This member of repoTags is used to set image tags for components from the control-plane
    /// repo.
    control_plane: String,
    /// This member of repoTags is used to set image tags for components from the data-plane repo.
    data_plane: String,
    /// This member of repoTags is used to set image tags for components from the extensions repo.
    extensions: String,
}

impl RepoTags {
    /// This is a getter for the control-plane image tag set on a helm chart.
    fn control_plane(&self) -> &str {
        self.control_plane.as_str()
    }

    /// This is a getter for the data-plane image tag set on a helm chart.
    fn data_plane(&self) -> &str {
        self.data_plane.as_str()
    }

    /// This is a getter for the extensions image tag set on a helm chart.
    fn extensions(&self) -> &str {
        self.extensions.as_str()
    }
}

/// This is used to deserialize the yaml object "io_engine", which contains configuration for the
/// io-engine DaemonSet.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct IoEngine {
    /// Tracing Loglevel details for the io-engine DaemonSet Pods.
    log_level: String,
}

impl IoEngine {
    /// This is a getter for the io-engine DaemonSet Pod's tracing logLevel.
    fn log_level(&self) -> &str {
        self.log_level.as_str()
    }
}

/// This is used to deserialize the yaml object 'eventing', v2.3.0 has it disabled by default,
/// the default thereafter has it enabled.
#[derive(Deserialize, Default)]
struct Eventing {
    // This value is defaulted to 'false' when 'Eventing' is absent in the yaml.
    // This works fine because we don't use the serde deserialized values during
    // the values.yaml merge. The merge is done with 'yq'. These are assumed values,
    // in case the value is absent (usually due to added features). This is used
    // to compare against new values (those bundled with the chart in the upgrade-job's
    // local filesystem) and decide if a yq 'set' is required. This default is not a
    // fallback value that is set in case the user's value's yaml is missing the value.
    /// This enables eventing and components when enabled.
    enabled: bool,
    /// This contains the values for the eventing-aggregator.
    #[serde(default)]
    aggregator: EventingAggregator,
}

impl Eventing {
    /// This is a predicate for the installation setting for eventing.
    fn enabled(&self) -> bool {
        self.enabled
    }

    /// This returns the init containers of the eventing-aggregator.
    fn aggregator_init_containers(&self) -> &[Container] {
        self.aggregator.init_containers()
    }
}

/// This is used to deserialize the yaml object 'eventing.aggregator'.
#[derive(Default, Deserialize)]
struct EventingAggregator {
    /// This contains the init containers of the eventing-aggregator.
    #[serde(default, rename(deserialize = "initContainers"))]
    init_containers: GenericContainers,
}

impl EventingAggregator {
    fn init_containers(&self) -> &[Container] {
        self.init_containers.containers()
    }
}

/// This is used to deserialize the yaml object 'csi'.
#[derive(Deserialize)]
struct Csi {
    /// This contains the image tags for the kubernetes-csi sidecar containers.
    image: CsiImage,
    /// This contains configuration for the CSI node.
    node: CsiNode,
}

impl Csi {
    /// This is a getter for the sig-storage/csi-provisioner image tag.
    fn provisioner_image_tag(&self) -> &str {
        self.image.provisioner_tag()
    }

    /// This is a getter for the sig-storage/csi-attacher image tag.
    fn attacher_image_tag(&self) -> &str {
        self.image.attacher_tag()
    }

    /// This is a getter for the sig-storage/csi-snapshotter image tag.
    fn snapshotter_image_tag(&self) -> &str {
        self.image.snapshotter_tag()
    }

    /// This is a getter for the sig-storage/snapshot-controller image tag.
    fn snapshot_controller_image_tag(&self) -> &str {
        self.image.snapshot_controller_tag()
    }

    /// This is a getter for the sig-storage/csi-node-driver-registrar image tag.
    fn node_driver_registrar_image_tag(&self) -> &str {
        self.image.node_driver_registrar_tag()
    }

    /// This is a getter for the sig-storage/csi-resizer image tag.
    fn resizer_image_tag(&self) -> &str {
        self.image.resizer_tag()
    }

    /// This is a getter for the CSI node NVMe io_timeout.
    fn node_nvme_io_timeout(&self) -> &str {
        self.node.nvme_io_timeout()
    }

    /// This returns the mount path value's key, the old one with the typo.
    fn deprecated_node_csi_mount_path(&self) -> &str {
        self.node.deprecated_plugin_mount_path()
    }

    fn csi_node_init_containers(&self) -> &[Container] {
        self.node.init_containers()
    }
}

/// This contains the image tags for the CSI sidecar containers.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct CsiImage {
    /// This is the image tag for the csi-provisioner container.
    provisioner_tag: String,
    /// This is the image tag for the csi-attacher container.
    attacher_tag: String,
    /// This is the image tag for the csi-snapshotter container.
    #[serde(default)]
    snapshotter_tag: String,
    /// This is the image tag for the snapshot-controller container.
    #[serde(default)]
    snapshot_controller_tag: String,
    /// This is the image tag for the csi-node-driver-registrar container.
    registrar_tag: String,
    /// This is the image tag for the csi-resizer container.
    #[serde(default)]
    resizer_tag: String,
}

impl CsiImage {
    /// This is a getter for provisionerTag.
    fn provisioner_tag(&self) -> &str {
        self.provisioner_tag.as_str()
    }

    /// This is a getter for attacherTag.
    fn attacher_tag(&self) -> &str {
        self.attacher_tag.as_str()
    }

    /// This is a getter for snapshotterTag.
    fn snapshotter_tag(&self) -> &str {
        self.snapshotter_tag.as_str()
    }

    /// This is a getter for snapshotControllerTag.
    fn snapshot_controller_tag(&self) -> &str {
        self.snapshot_controller_tag.as_str()
    }

    /// This is a getter for registrarTag.
    fn node_driver_registrar_tag(&self) -> &str {
        self.registrar_tag.as_str()
    }

    /// This is a getter for resizerTag.
    fn resizer_tag(&self) -> &str {
        self.resizer_tag.as_str()
    }
}

/// This is used to deserialize the yaml object 'csi.node'.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct CsiNode {
    nvme: CsiNodeNvme,
    #[serde(default, rename(deserialize = "pluginMounthPath"))]
    deprecated_plugin_mount_path: String,
    #[serde(default)]
    init_containers: GenericContainers,
}

impl CsiNode {
    /// This is a getter for the NVMe IO timeout.
    fn nvme_io_timeout(&self) -> &str {
        self.nvme.io_timeout()
    }

    /// This returns the csi node mount path key's value. The key had a typo, it's been removed.
    fn deprecated_plugin_mount_path(&self) -> &str {
        self.deprecated_plugin_mount_path.as_str()
    }

    fn init_containers(&self) -> &[Container] {
        self.init_containers.containers()
    }
}

/// This is used to deserialize the yaml object 'csi.node.nvme'.
#[derive(Deserialize)]
struct CsiNodeNvme {
    io_timeout: String,
}

impl CsiNodeNvme {
    /// This is a getter for the IO timeout configuration.
    fn io_timeout(&self) -> &str {
        self.io_timeout.as_str()
    }
}

/// This is used to deserialize the yaml object 'alloy'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Alloy {
    /// This is the yaml object which contains the alloy container's configuration.
    alloy: AlloyAgent,
    /// This is the yaml object which contains the configuration of the workload which the
    /// alloy helm chart generates, i.e. a DaemonSet, by default.
    controller: AlloyController,
}

impl Alloy {
    /// This is a getter for the alloy container's data directory.
    fn storage_path(&self) -> &str {
        self.alloy.storage_path()
    }

    /// This is a getter for the alloy configuration, which is a helm template.
    fn config_map_content(&self) -> &str {
        self.alloy.config_map_content()
    }

    /// This is a getter for the alloy container's extra environment variables.
    fn extra_env(&self) -> &[EnvVar] {
        self.alloy.extra_env()
    }

    /// This is a getter for the alloy container's extra volumeMounts.
    fn extra_mounts(&self) -> &[VolumeMount] {
        self.alloy.extra_mounts()
    }

    /// This is a getter for the alloy controller Pods' extra volumes.
    fn controller_extra_volumes(&self) -> &[Volume] {
        self.controller.extra_volumes()
    }
}

/// This is used to deserialize the yaml object 'alloy.alloy'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AlloyAgent {
    /// This is the alloy container's data directory, which is the value of its
    /// '--storage.path' argument.
    #[serde(rename(deserialize = "storagePath"))]
    storage_path: String,
    /// These are the environment variables which are added to the alloy container, over and
    /// above the ones which the alloy helm chart adds by itself.
    #[serde(rename(deserialize = "extraEnv"))]
    extra_env: Vec<EnvVar>,
    /// This is the yaml object which contains the alloy container's volume mounts.
    mounts: AlloyAgentMounts,
    /// This is the yaml object which contains the alloy configuration.
    #[serde(rename(deserialize = "configMap"))]
    config_map: AlloyAgentConfigMap,
}

impl AlloyAgent {
    /// This is a getter for the alloy container's data directory.
    fn storage_path(&self) -> &str {
        self.storage_path.as_str()
    }

    /// This is a getter for the alloy configuration, which is a helm template.
    fn config_map_content(&self) -> &str {
        self.config_map.content()
    }

    /// This is a getter for the alloy container's extra environment variables.
    fn extra_env(&self) -> &[EnvVar] {
        self.extra_env.as_slice()
    }

    /// This is a getter for the alloy container's extra volumeMounts.
    fn extra_mounts(&self) -> &[VolumeMount] {
        self.mounts.extra()
    }
}

/// This is used to deserialize the yaml object 'alloy.alloy.mounts'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AlloyAgentMounts {
    /// These are the volumeMounts which are added to the alloy container, over and above
    /// the ones which the alloy helm chart adds based on its own toggles.
    extra: Vec<VolumeMount>,
}

impl AlloyAgentMounts {
    /// This is a getter for the alloy container's extra volumeMounts.
    fn extra(&self) -> &[VolumeMount] {
        self.extra.as_slice()
    }
}

/// This is used to deserialize the yaml object 'alloy.alloy.configMap'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AlloyAgentConfigMap {
    /// This is the alloy configuration, which is a helm template.
    content: String,
}

impl AlloyAgentConfigMap {
    /// This is a getter for the alloy configuration, which is a helm template.
    fn content(&self) -> &str {
        self.content.as_str()
    }
}

/// This is used to deserialize the yaml object 'alloy.controller'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AlloyController {
    /// This is the yaml object which contains the alloy controller Pods' volumes.
    volumes: AlloyControllerVolumes,
}

impl AlloyController {
    /// This is a getter for the alloy controller Pods' extra volumes.
    fn extra_volumes(&self) -> &[Volume] {
        self.volumes.extra()
    }
}

/// This is used to deserialize the yaml object 'alloy.controller.volumes'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AlloyControllerVolumes {
    /// These are the volumes which are added to the alloy controller's Pods, over and above
    /// the ones which the alloy helm chart adds based on its own toggles.
    extra: Vec<Volume>,
}

impl AlloyControllerVolumes {
    /// This is a getter for the alloy controller Pods' extra volumes.
    fn extra(&self) -> &[Volume] {
        self.extra.as_slice()
    }
}

/// This is used to deserialize the yaml object 'loki-stack'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct LokiStack {
    filebeat: Filebeat,
    grafana: Grafana,
    logstash: Logstash,
    loki: Loki,
    prometheus: Prometheus,
    promtail: Promtail,
}

impl LokiStack {
    /// This is a getter for the promtail scrapeConfigs value.
    fn promtail_scrape_configs(&self) -> &str {
        self.promtail.scrape_configs()
    }

    /// This is a getter for the value of 'promtail.config.file'.
    fn promtail_config_file(&self) -> &str {
        self.promtail.config_file()
    }

    /// This returns the config.snippets.extraClientConfigs from the promtail helm chart v3.11.0.
    fn deprecated_promtail_extra_client_configs(&self) -> &str {
        self.promtail.deprecated_extra_client_configs()
    }

    /// This is a getter for the deprecated 'lokiAddress' field in the promtail helm chart v3.11.0.
    fn deprecated_promtail_loki_address(&self) -> &str {
        self.promtail.deprecated_loki_address()
    }

    /// This is a getter for the loki/loki container's image tag.
    fn loki_image_tag(&self) -> &str {
        self.loki.image_tag()
    }

    fn loki_init_containers(&self) -> &[Container] {
        self.loki.init_containers()
    }

    /// This is a getter for the initContainer array from promtail chart v6.13.1.
    fn promtail_init_container(&self) -> Vec<Container> {
        self.promtail.init_container()
    }

    /// This is a getter for the readinessProbe HTTP GET path from promtail chart v6.13.1.
    fn promtail_readiness_probe_http_get_path(&self) -> String {
        self.promtail.readiness_probe_http_get_path()
    }

    /// This is a getter for the filebeat image tag from the loki-stack helm chart.
    fn filebeat_image_tag(&self) -> &str {
        self.filebeat.image_tag()
    }

    /// This is a getter for the logstash image tag from the loki-stack helm chart.
    fn logstash_image_tag(&self) -> &str {
        self.logstash.image_tag()
    }

    /// This is a getter for the curlimages/curl container's image tag from the grafana chart.
    fn grafana_download_dashboards_image_tag(&self) -> &str {
        self.grafana.download_dashboards_image_tag()
    }

    /// This is a getter for the grafana/grafana container's image tag from the grafana chart.
    fn grafana_image_tag(&self) -> &str {
        self.grafana.image_tag()
    }

    /// This is a getter for the kiwigrid/k8s-sidecar container's image tag from the grafana chart.
    fn grafana_sidecar_image_tag(&self) -> &str {
        self.grafana.sidecar_image_tag()
    }

    /// This is a getter for the prometheus/alertmanager container's image tag.
    fn prometheus_alertmanager_image_tag(&self) -> &str {
        self.prometheus.alertmanager_image_tag()
    }

    /// This is a getter for the prometheus/node-exporter container's image tag.
    fn prometheus_node_exporter_image_tag(&self) -> &str {
        self.prometheus.node_exporter_image_tag()
    }

    /// This is a getter for the prom/pushgateway container's image tag.
    fn prometheus_pushgateway_image_tag(&self) -> &str {
        self.prometheus.pushgateway_image_tag()
    }

    /// This is a getter for the prometheus/prometheus container's image tag.
    fn prometheus_server_image_tag(&self) -> &str {
        self.prometheus.server_image_tag()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.filebeat'.
#[derive(Default, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct Filebeat {
    #[serde(default)]
    image_tag: String,
}

impl Filebeat {
    /// This is a getter for the Filebeat image tag.
    fn image_tag(&self) -> &str {
        self.image_tag.as_str()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.grafana'.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct Grafana {
    download_dashboards_image: GrafanaDownloadDashboardsImage,
    image: GenericImage,
    sidecar: GrafanaSidecar,
}

impl Grafana {
    /// This is getter for the curlimages/curl container image tag.
    fn download_dashboards_image_tag(&self) -> &str {
        self.download_dashboards_image.tag()
    }

    /// This is getter for the grafana/grafana container image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }

    /// This is a getter for the kiwigrid/k8s-sidecar sidecar container image tag.
    fn sidecar_image_tag(&self) -> &str {
        self.sidecar.image_tag()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.grafana.downloadDashboardsImage'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GrafanaDownloadDashboardsImage {
    tag: String,
}

impl GrafanaDownloadDashboardsImage {
    /// This is a getter for the curlimages/curl container image on the grafana chart.
    fn tag(&self) -> &str {
        self.tag.as_str()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.grafana.sidecar'.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GrafanaSidecar {
    image: GenericImage,
}

impl GrafanaSidecar {
    /// This is a getter for the kiwigrid/k8s-sidecar sidecar container image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.logstash'.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct Logstash {
    image_tag: String,
}

impl Logstash {
    /// This is a getter for the Logstash image tag.
    fn image_tag(&self) -> &str {
        self.image_tag.as_str()
    }
}

/// This is used to deserialize the YAML object 'loki-stack.loki'.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct Loki {
    image: GenericImage,
    init_containers: Vec<Container>,
}

impl Loki {
    fn image_tag(&self) -> &str {
        self.image.tag()
    }

    fn init_containers(&self) -> &[Container] {
        self.init_containers.as_slice()
    }
}

/// This is used to deserialize the yaml object 'loki-stack.prometheus'.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct Prometheus {
    alertmanager: PrometheusAlertmanager,
    node_exporter: PrometheusNodeExporter,
    pushgateway: PrometheusPushgateway,
    server: PrometheusServer,
}

impl Prometheus {
    /// Returns the image tag of the alertmanager container.
    fn alertmanager_image_tag(&self) -> &str {
        self.alertmanager.image_tag()
    }

    /// Returns the image tag of the nodeExporter container.
    fn node_exporter_image_tag(&self) -> &str {
        self.node_exporter.image_tag()
    }

    /// Returns the pushgateway container's image tag.
    fn pushgateway_image_tag(&self) -> &str {
        self.pushgateway.image_tag()
    }

    /// Returns the prometheus server's container image tag.
    fn server_image_tag(&self) -> &str {
        self.server.image_tag()
    }
}

/// This is used to deserialize the prometheus chart's alertmanager YAML object.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PrometheusAlertmanager {
    image: GenericImage,
}

impl PrometheusAlertmanager {
    /// This is the prometheus alert manager container image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the prometheus chart's nodeExporter YAML object.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PrometheusNodeExporter {
    image: GenericImage,
}

impl PrometheusNodeExporter {
    /// This is the Prometheus Node Exporter container image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the prometheus chart's pushgateway YAML object.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PrometheusPushgateway {
    image: GenericImage,
}

impl PrometheusPushgateway {
    /// This is the Prometheus Push gateway container image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the prometheus chart's server YAML object.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PrometheusServer {
    image: GenericImage,
}

impl PrometheusServer {
    /// This is the Prometheus Server image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the yaml object 'promtail'.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct Promtail {
    config: PromtailConfig,
    init_container: PromtailInitContainer,
    readiness_probe: Probe,
}

impl Promtail {
    /// This returns the promtail.config.snippets.scrapeConfigs as an &str.
    fn scrape_configs(&self) -> &str {
        self.config.scrape_configs()
    }

    /// This returns 'promtail.config.file'.
    fn config_file(&self) -> &str {
        self.config.file()
    }

    /// This returns the config.snippets.extraClientConfigs from the promtail helm chart v3.11.0.
    fn deprecated_extra_client_configs(&self) -> &str {
        self.config.deprecated_extra_client_configs()
    }

    /// This is the deprecated field for the loki address in an older loki-stack helm chart.
    fn deprecated_loki_address(&self) -> &str {
        self.config.deprecated_loki_address()
    }

    /// This returns the promtail init container configuration from both the older deprecated
    /// loki-stack chart and the newer loki-stack chart.
    fn init_container(&self) -> Vec<Container> {
        match &self.init_container {
            PromtailInitContainer::DeprecatedInitContainer {} => Vec::<Container>::default(),
            PromtailInitContainer::InitContainer(containers) => containers.clone(),
        }
    }

    /// This returns the readiness probe http get path for the loki-stack promtail.
    fn readiness_probe_http_get_path(&self) -> String {
        self.readiness_probe
            .http_get
            .clone()
            .unwrap_or_default()
            .path
            .unwrap_or_default()
    }
}

/// This is used to deserialize the promtail.config yaml object.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PromtailConfig {
    #[serde(rename(deserialize = "lokiAddress"))]
    deprecated_loki_address: String,
    file: String,
    snippets: PromtailConfigSnippets,
}

impl PromtailConfig {
    /// This returns the config.snippets.scrapeConfigs as an &str.
    fn scrape_configs(&self) -> &str {
        self.snippets.scrape_configs()
    }

    /// This returns the config.file multi-line literal.
    fn file(&self) -> &str {
        self.file.as_str()
    }

    /// This returns the snippets.extraClientConfigs from the promtail helm chart v3.11.0.
    fn deprecated_extra_client_configs(&self) -> &str {
        self.snippets.deprecated_extra_client_configs()
    }

    /// This is a getter for the lokiAddress in the loki helm chart v2.6.4.
    fn deprecated_loki_address(&self) -> &str {
        self.deprecated_loki_address.as_str()
    }
}

/// This is used to deserialize the config.snippets yaml object.
#[derive(Default, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct PromtailConfigSnippets {
    #[serde(default, rename(deserialize = "extraClientConfigs"))]
    deprecated_extra_client_configs: String,
    scrape_configs: String,
}

impl PromtailConfigSnippets {
    /// This returns the snippets.scrapeConfigs as an &str.
    fn scrape_configs(&self) -> &str {
        self.scrape_configs.as_str()
    }

    /// This returns the snippets.extraClientConfigs from the promtail helm chart v3.11.0.
    fn deprecated_extra_client_configs(&self) -> &str {
        self.deprecated_extra_client_configs.as_str()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PromtailInitContainer {
    DeprecatedInitContainer {},
    InitContainer(Vec<Container>),
}

impl Default for PromtailInitContainer {
    fn default() -> Self {
        Self::InitContainer(Vec::<Container>::new())
    }
}

/// This is used to serialize the config.clients yaml object in promtail chart v6.13.1
/// when migrating from promtail v3.11.0 to v6.13.1.
#[derive(Debug, Serialize)]
pub struct PromtailConfigClient {
    url: String,
}

impl PromtailConfigClient {
    /// Create a new PromtailConfigClient with a url.
    pub(crate) fn with_url<U>(url: U) -> Self
    where
        U: ToString,
    {
        Self {
            url: url.to_string(),
        }
    }
}

/// This is used to deserialize the yaml object 'loki', i.e. the helm values of the grafana/loki
/// helm chart.
#[derive(Deserialize)]
struct LokiChart {
    minio: Option<LokiMinio>,
}

impl LokiChart {
    /// This is a getter for the minio container's image repository.
    fn minio_image_repo(&self) -> &str {
        self.minio
            .as_ref()
            .map(LokiMinio::image_repo)
            .unwrap_or_default()
    }

    /// This is a getter for the minio client (mc) containers' image repository.
    fn minio_mc_image_repo(&self) -> &str {
        self.minio
            .as_ref()
            .map(LokiMinio::mc_image_repo)
            .unwrap_or_default()
    }
}

/// This is used to deserialize the yaml object 'loki.minio', i.e. the helm values of the loki
/// chart's minio dependency chart.
#[derive(Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
struct LokiMinio {
    image: Option<GenericImage>,
    mc_image: Option<GenericImage>,
}

impl LokiMinio {
    /// This is a getter for the minio container's image repository.
    fn image_repo(&self) -> &str {
        self.image
            .as_ref()
            .map(GenericImage::repository)
            .unwrap_or_default()
    }

    /// This is a getter for the minio client (mc) containers' image repository.
    fn mc_image_repo(&self) -> &str {
        self.mc_image
            .as_ref()
            .map(GenericImage::repository)
            .unwrap_or_default()
    }
}

/// This is used to deserialize the helm values of the localpv-provisioner helm chart.
#[derive(Default, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
struct LocalpvProvisioner {
    localpv: LocalpvProvisionerLocalpv,
    helper_pod: LocalpvProvisionerHelperPod,
}

impl LocalpvProvisioner {
    /// This is a getter for the container image tag of the provisioner-localpv container.
    fn provisioner_image_tag(&self) -> &str {
        self.localpv.image_tag()
    }

    /// This is a getter for the linux-utils helper container's image tag.
    fn helper_image_tag(&self) -> &str {
        self.helper_pod.image_tag()
    }
}

/// This is used to deserialize the 'localpv' yaml object in the localpv-provisioner helm chart.
#[derive(Default, Deserialize)]
struct LocalpvProvisionerLocalpv {
    #[serde(default)]
    image: GenericImage,
}

impl LocalpvProvisionerLocalpv {
    /// This is getter for the openebs/provisioner-localpv container's image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize various 'image' yaml objects in the localpv-provisioner helm
/// chart.
#[derive(Default, Deserialize)]
struct GenericImage {
    #[serde(default)]
    tag: String,
    #[serde(default)]
    repository: String,
}

impl GenericImage {
    /// This is getter for various container image tags.
    fn tag(&self) -> &str {
        self.tag.as_str()
    }
    /// This is a getter for the various container image repositories.
    fn repository(&self) -> &str {
        self.repository.as_str()
    }
}

/// This is used to deserialize the 'helperPod' yaml object in the localpv-provisioner helm chart.
#[derive(Default, Deserialize)]
struct LocalpvProvisionerHelperPod {
    #[serde(default)]
    image: GenericImage,
}

impl LocalpvProvisionerHelperPod {
    /// This is getter for the openebs/linux-utils helper pod container's image tag.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}

/// This is used to deserialize the '.jaeger' yaml object.
#[derive(Deserialize)]
struct Jaeger {
    agent: GenericInitContainer,
    #[serde(default)]
    collector: GenericInitContainer,
}

impl Jaeger {
    /// This returns the init containers from the base jaeger agent.
    fn agent_init_container(&self) -> &[Container] {
        self.agent.init_container()
    }

    fn collector_init_container(&self) -> &[Container] {
        self.collector.init_container()
    }
}

/// This is used to deserialize the '.nats' yaml object, which has the values of the nats helm
/// chart. The object is kept as it is, because the values of the two chart versions have no keys
/// in common to describe with a struct. The 0.x chart is told from the 2.x chart, and the 0.x
/// chart's cluster setup is read, with the getters below.
#[derive(Default, Deserialize)]
#[serde(transparent)]
struct Nats(serde_yaml::Value);

impl Nats {
    /// Returns true if this is the values object of the 0.x nats chart. The 0.x chart keeps the
    /// server's settings in the '.nats' object, which the 2.x chart doesn't have, it has
    /// '.config' instead.
    fn is_v0(&self) -> bool {
        self.0.get("nats").is_some_and(|nats| !nats.is_null())
    }

    /// This is the cluster setup of the 0.x chart. In the 2.x chart, it is '.config.cluster'.
    fn cluster_enabled(&self) -> Option<bool> {
        self.0.get("cluster")?.get("enabled")?.as_bool()
    }

    fn cluster_replicas(&self) -> Option<u64> {
        self.0.get("cluster")?.get("replicas")?.as_u64()
    }

    /// Returns the whole object.
    fn values(&self) -> &serde_yaml::Value {
        &self.0
    }
}

/// This is used to deserialize the '.jaeger-operator' yaml object.
#[derive(Default, Deserialize)]
struct JaegerOperator {
    #[serde(default)]
    image: GenericImage,
}

impl JaegerOperator {
    /// This returns the image tag of the jaeger-operator from the jaeger-operator helm chart.
    fn image_tag(&self) -> &str {
        self.image.tag()
    }
}
