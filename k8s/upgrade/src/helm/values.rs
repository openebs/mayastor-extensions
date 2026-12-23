use crate::{
    common::{
        constants::{
            TWO_DOT_EIGHT, TWO_DOT_FIVE, TWO_DOT_FOUR, TWO_DOT_ONE, TWO_DOT_O_RC_ONE,
            TWO_DOT_SEVEN_DOT_THREE, TWO_DOT_SEVEN_DOT_TWO, TWO_DOT_SIX, TWO_DOT_TEN,
            TWO_DOT_THIRTEEN, TWO_DOT_THREE,
        },
        error::{
            DeserializePromtailExtraConfig, Result, SemverParse, SerializeAlloyExtraEnvToJson,
            SerializeAlloyExtraMountToJson, SerializeAlloyExtraVolumeToJson,
            SerializeBaseInitContainersToJson, SerializeBaseInitCoreContainersToJson,
            SerializeBaseInitHaNodeContainersToJson, SerializeBaseInitRestContainerToJson,
            SerializeCsiNodeInitContainersToJson, SerializeEventingAggregatorInitContainersToJson,
            SerializeJaegerAgentInitContainerToJson, SerializeJaegerCollectorInitContainerToJson,
            SerializeLokiInitContainersToJson, SerializeNatsValuesToJson,
            SerializePromtailConfigClientToJson, SerializePromtailExtraConfigToJson,
            SerializePromtailInitContainerToJson,
        },
        file::write_to_tempfile,
        kube::client as KubeClient,
    },
    helm::{
        chart::{CoreValues, PromtailConfigClient},
        yaml::yq::{YamlKey, YqV4},
    },
};
use kube::ResourceExt;
use semver::Version;
use snafu::ResultExt;
use std::{collections::HashMap, path::Path};
use tempfile::NamedTempFile as TempFile;

/// This compiles all of the helm values options to be passed during the helm chart upgrade.
/// The helm-chart to helm-chart upgrade has two sets of helm-values. They should both be
/// deserialized prior to calling this.
/// Parameters:
///     source_version: &Version --> The helm chart version of the source helm chart. Because the
/// source chart is already installed, this value may be deserialized as a helm releaseElement
/// (https://github.com/helm/helm/blob/v3.13.2/cmd/helm/list.go#L141) member, from a `helm list`
/// output. The 'chart' may then be split into chart-name and chart-version.
///     target_version: &Version --> The helm chart version of the target helm chart. The target
/// helm chart should be available in the local filesystem. The value may be picked out from the
/// Chart.yaml file (version, not appVersion) in the helm chart directory.
///     source_values: &CoreValues --> This is the deserialized struct generated from the helm
/// values of the source chart. The values are sourced from `helm get values --all -o yaml`
///     target_values: &CoreValues --> This is the deserialized struct generated from the
/// locally available target helm chart's values.yaml file.
///     source_values_buf: Vec<u8> --> This is the value that is read from the `helm get values
/// --all -o yaml` output. This is required in a buffer so that it may be written to a file and
/// used with the yq-go binary.
///     target_values_filepath --> This is simply the path to the values.yaml file for the target
/// helm chart, which is available locally.
///     chart_dir --> This is the path to a directory that yq-go may use to write its output file
/// into. The output file will be a merged values.yaml with special values set as per requirement
/// (based on source_version and target_version).
pub(crate) async fn generate_values_yaml_file<P, Q>(
    source_version: &Version,
    target_version: &Version,
    source_values: &CoreValues,
    target_values: &CoreValues,
    source_values_buf: Vec<u8>,
    target_values_filepath: P,
    chart_dir: Q,
) -> Result<TempFile>
where
    P: AsRef<Path>,
    Q: AsRef<Path>,
{
    // Write the source_values buffer fetched from the installed helm release to a temporary file.
    let source_values_file: TempFile =
        write_to_tempfile(Some(chart_dir.as_ref()), source_values_buf.as_slice())?;

    // Resultant values yaml for helm upgrade command.
    // Merge the source values with the target values.
    let yq = YqV4::new()?;
    let upgrade_values_yaml =
        yq.merge_files(source_values_file.path(), target_values_filepath.as_ref())?;
    let upgrade_values_file: TempFile =
        write_to_tempfile(Some(chart_dir.as_ref()), upgrade_values_yaml.as_slice())?;

    // Not using semver::VersionReq because expressions like '>=2.1.0' don't include
    // 2.3.0-rc.0. 2.3.0, 2.4.0, etc. are supported. So, not using VersionReq in the
    // below comparisons because of this.

    // Specific special-case values for version 2.0.x.
    let two_dot_o_rc_one = Version::parse(TWO_DOT_O_RC_ONE).context(SemverParse {
        version_string: TWO_DOT_O_RC_ONE.to_string(),
    })?;

    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_ONE) {
        let log_level_to_replace = "info,io_engine=info";

        if source_values.io_engine_log_level().eq(log_level_to_replace)
            && target_values.io_engine_log_level().ne(log_level_to_replace)
        {
            yq.set_quoted_string_value(
                YamlKey::try_from(".io_engine.logLevel")?,
                target_values.io_engine_log_level(),
                upgrade_values_file.path(),
            )?;
        }
    }

    // Specific special-case values for to-version >=2.1.x.
    if target_version.ge(&TWO_DOT_ONE) {
        // RepoTags fields will also be set to the values found in the target helm values file
        // (low_priority file). This is so integration tests which use specific repo commits can
        // upgrade to a custom helm chart.
        yq.set_quoted_string_value(
            YamlKey::try_from(".image.repoTags.controlPlane")?,
            target_values.control_plane_repotag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".image.repoTags.dataPlane")?,
            target_values.data_plane_repotag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".image.repoTags.extensions")?,
            target_values.extensions_repotag(),
            upgrade_values_file.path(),
        )?;
    }

    // Specific special-case values for version 2.3.x.
    if source_version.ge(&TWO_DOT_THREE)
        && source_version.lt(&TWO_DOT_FOUR)
        && source_values
            .eventing_enabled()
            .ne(&target_values.eventing_enabled())
    {
        yq.set_unquoted_value(
            YamlKey::try_from(".eventing.enabled")?,
            target_values.eventing_enabled(),
            upgrade_values_file.path(),
        )?;
    }

    // Special-case values for 2.5.x.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_FIVE) {
        // promtail
        let scrape_configs_to_replace = r"- job_name: {{ .Release.Name }}-pods-name
  pipeline_stages:
    - docker: {}
  kubernetes_sd_configs:
  - role: pod
  relabel_configs:
  - source_labels:
    - __meta_kubernetes_pod_node_name
    target_label: hostname
    action: replace
  - action: labelmap
    regex: __meta_kubernetes_pod_label_(.+)
  - action: keep
    source_labels:
    - __meta_kubernetes_pod_label_openebs_io_logging
    regex: true
    target_label: {{ .Release.Name }}_component
  - action: replace
    replacement: $1
    separator: /
    source_labels:
    - __meta_kubernetes_namespace
    target_label: job
  - action: replace
    source_labels:
    - __meta_kubernetes_pod_name
    target_label: pod
  - action: replace
    source_labels:
    - __meta_kubernetes_pod_container_name
    target_label: container
  - replacement: /var/log/pods/*$1/*.log
    separator: /
    source_labels:
    - __meta_kubernetes_pod_uid
    - __meta_kubernetes_pod_container_name
    target_label: __path__
";
        if source_values
            .loki_stack_promtail_scrape_configs()
            .eq(scrape_configs_to_replace)
            && target_values
                .loki_stack_promtail_scrape_configs()
                .ne(scrape_configs_to_replace)
        {
            yq.set_quoted_string_value(
                YamlKey::try_from(".loki-stack.promtail.config.snippets.scrapeConfigs")?,
                target_values.loki_stack_promtail_scrape_configs(),
                upgrade_values_file.path(),
            )?;
        }

        // io_timeout
        let io_timeout_to_replace = "30";
        if source_values
            .csi_node_nvme_io_timeout()
            .eq(io_timeout_to_replace)
            && target_values
                .csi_node_nvme_io_timeout()
                .ne(io_timeout_to_replace)
        {
            yq.set_quoted_string_value(
                YamlKey::try_from(".csi.node.nvme.io_timeout")?,
                target_values.csi_node_nvme_io_timeout(),
                upgrade_values_file.path(),
            )?;
        }
    }

    // Special-case values for 2.6.x.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_SIX) {
        // LocalPV Device mode was removed in OpenEBS/Dynamic LocalPV v4.0.0.
        // Mayastor 2.6 uses Dynamic LocalPV v4.0.0 as a dependency.
        yq.delete_object(
            YamlKey::try_from(".localpv-provisioner.deviceClass")?,
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".localpv-provisioner.localpv.waitForBDBindTimeoutRetryCount")?,
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".localpv-provisioner.openebsNDM")?,
            upgrade_values_file.path(),
        )?;

        // Switch out image tag for the latest one.
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.loki.image.tag")?,
            target_values.loki_stack_loki_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.filebeat.imageTag")?,
            target_values.filebeat_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.logstash.imageTag")?,
            target_values.logstash_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.grafana.downloadDashboardsImage.tag")?,
            target_values.grafana_download_dashboards_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.grafana.image.tag")?,
            target_values.grafana_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.grafana.sidecar.image.tag")?,
            target_values.grafana_sidecar_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.prometheus.alertmanager.image.tag")?,
            target_values.prometheus_alertmanager_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.prometheus.nodeExporter.image.tag")?,
            target_values.prometheus_node_exporter_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.prometheus.pushgateway.image.tag")?,
            target_values.prometheus_pushgateway_image_tag(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.prometheus.server.image.tag")?,
            target_values.prometheus_server_image_tag(),
            upgrade_values_file.path(),
        )?;

        // Delete deprecated objects.
        yq.delete_object(
            YamlKey::try_from(".loki-stack.loki.config.ingester.lifecycler.ring.kvstore")?,
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".loki-stack.promtail.config.snippets.extraClientConfigs")?,
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".loki-stack.promtail.initContainer")?,
            upgrade_values_file.path(),
        )?;

        loki_address_to_clients(source_values, upgrade_values_file.path(), &yq)?;

        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.promtail.config.file")?,
            target_values.loki_stack_promtail_config_file(),
            upgrade_values_file.path(),
        )?;
        for container in target_values.promtail_init_container() {
            let init_container = serde_json::to_string(&container).context(
                SerializePromtailInitContainerToJson {
                    object: container.clone(),
                },
            )?;
            yq.append_to_object(
                YamlKey::try_from(".loki-stack.promtail.initContainer")?,
                init_container,
                upgrade_values_file.path(),
            )?;
        }
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki-stack.promtail.readinessProbe.httpGet.path")?,
            target_values
                .promtail_readiness_probe_http_get_path()
                .as_str(),
            upgrade_values_file.path(),
        )?;

        // This helm value key was changed:
        // Ref: https://github.com/openebs/mayastor-extensions/pull/419
        yq.set_quoted_string_value(
            YamlKey::try_from(".base.logging.silenceLevel")?,
            source_values.deprecated_log_silence_level(),
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".base.logSilenceLevel")?,
            upgrade_values_file.path(),
        )?;

        // This is a fix for a typo in the .csi.node.pluginMounthPath key.
        // It was fixed, and the key now is called .csi.node.pluginMountPath.
        yq.set_quoted_string_value(
            YamlKey::try_from(".csi.node.pluginMountPath")?,
            source_values.deprecated_node_csi_mount_path(),
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".csi.node.pluginMounthPath")?,
            upgrade_values_file.path(),
        )?;

        // This sets the image tag for the jaeger-operator. This is required for the
        // jaeger-operator dependency update from 2.50.0 to 2.50.1.
        yq.set_quoted_string_value(
            YamlKey::try_from(".jaeger-operator.image.tag")?,
            source_values.jaeger_operator_image_tag(),
            upgrade_values_file.path(),
        )?;
    }

    // Special-case values for 2.7.2.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_SEVEN_DOT_TWO) {
        yq.delete_object(
            YamlKey::try_from(".localpv-provisioner.release")?,
            upgrade_values_file.path(),
        )?;

        let image_tag_to_remove = String::from("busybox:latest");
        // if base.initContainers.containers elements contain the image key
        if source_values
            .base_init_containers()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let init_containers_key = YamlKey::try_from(".base.initContainers.containers")?;

            yq.delete_object(init_containers_key.clone(), upgrade_values_file.path())?;

            for container in target_values.base_init_containers() {
                let container_val = serde_json::to_string(container).context(
                    SerializeBaseInitContainersToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    init_containers_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // if base.initCoreContainers.containers elements contain the image key
        if source_values
            .base_init_core_containers()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let init_core_containers_key =
                YamlKey::try_from(".base.initCoreContainers.containers")?;

            yq.delete_object(init_core_containers_key.clone(), upgrade_values_file.path())?;

            for container in target_values.base_init_core_containers() {
                let container_val = serde_json::to_string(container).context(
                    SerializeBaseInitCoreContainersToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    init_core_containers_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // if base.initHaNodeContainers.containers elements contain the image key
        if source_values
            .base_init_ha_node_containers()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let init_ha_node_containers_key =
                YamlKey::try_from(".base.initHaNodeContainers.containers")?;

            yq.delete_object(
                init_ha_node_containers_key.clone(),
                upgrade_values_file.path(),
            )?;

            for container in target_values.base_init_ha_node_containers() {
                let container_val = serde_json::to_string(container).context(
                    SerializeBaseInitHaNodeContainersToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    init_ha_node_containers_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // if base.initRestContainer.initContainer elements contain the image key
        if source_values
            .base_init_rest_container()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let init_rest_container_key =
                YamlKey::try_from(".base.initRestContainer.initContainer")?;

            yq.delete_object(init_rest_container_key.clone(), upgrade_values_file.path())?;

            for container in target_values.base_init_rest_container() {
                let container_val = serde_json::to_string(container).context(
                    SerializeBaseInitRestContainerToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    init_rest_container_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // if the base.jaeger.agent.initContainer index contain the image key
        if source_values
            .base_jaeger_agent_init_container()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let jaeger_agent_init_container_key =
                YamlKey::try_from(".base.jaeger.agent.initContainer")?;

            yq.delete_object(
                jaeger_agent_init_container_key.clone(),
                upgrade_values_file.path(),
            )?;

            for container in target_values.base_jaeger_agent_init_container() {
                let container_val = serde_json::to_string(container).context(
                    SerializeJaegerAgentInitContainerToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    jaeger_agent_init_container_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }
    }

    // Special-case values for 2.7.3.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_SEVEN_DOT_THREE) {
        yq.delete_object(
            YamlKey::try_from(".etcd.initialClusterState")?,
            upgrade_values_file.path(),
        )?;
    }

    // Special-case values for 2.8.0.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_EIGHT) {
        let image_tag_to_remove = String::from("busybox:latest");
        // if base.jaeger.collector.initContainer elements contain the image key
        if source_values
            .base_jaeger_collector_init_container()
            .iter()
            .filter_map(|container| container.image.clone())
            .collect::<Vec<_>>()
            .contains(&image_tag_to_remove)
        {
            let jaeger_collector_init_container_key =
                YamlKey::try_from(".base.jaeger.collector.initContainer")?;

            yq.delete_object(
                jaeger_collector_init_container_key.clone(),
                upgrade_values_file.path(),
            )?;

            for container in target_values.base_jaeger_collector_init_container() {
                let container_val = serde_json::to_string(container).context(
                    SerializeJaegerCollectorInitContainerToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    jaeger_collector_init_container_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        let container_to_replace = String::from("nvme-tcp-probe");
        if source_values
            .csi_node_init_containers()
            .iter()
            .map(|container| container.name.clone())
            .collect::<Vec<_>>()
            .contains(&container_to_replace)
        {
            let csi_node_init_containers_key =
                YamlKey::try_from(".csi.node.initContainers.containers")?;

            yq.delete_object(
                csi_node_init_containers_key.clone(),
                upgrade_values_file.path(),
            )?;

            for container in target_values.csi_node_init_containers() {
                let container_val = serde_json::to_string(container).context(
                    SerializeCsiNodeInitContainersToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    csi_node_init_containers_key.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        {
            let loki_init_containers = YamlKey::try_from(".loki-stack.loki.initContainers")?;

            yq.delete_object(loki_init_containers.clone(), upgrade_values_file.path())?;

            for container in target_values.loki_stack_loki_init_containers() {
                let container_val = serde_json::to_string(container).context(
                    SerializeLokiInitContainersToJson {
                        object: container.clone(),
                    },
                )?;
                yq.append_to_array(
                    loki_init_containers.clone(),
                    container_val,
                    upgrade_values_file.path(),
                )?;
            }
        }
    }

    // Special-case values for 2.10.0.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_TEN) {
        if let Some(etcd_deprecated_client_secure_transport) =
            source_values.etcd_deprecated_client_secure_transport()
        {
            yq.delete_object(
                YamlKey::try_from(".etcd.client")?,
                upgrade_values_file.path(),
            )?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.auth.client.secureTransport")?,
                etcd_deprecated_client_secure_transport,
                upgrade_values_file.path(),
            )?;
        }

        if let Some(etcd_deprecated_peer_secure_transport) =
            source_values.etcd_deprecated_peer_secure_transport()
        {
            yq.delete_object(YamlKey::try_from(".etcd.peer")?, upgrade_values_file.path())?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.auth.peer.secureTransport")?,
                etcd_deprecated_peer_secure_transport,
                upgrade_values_file.path(),
            )?;
        }

        yq.delete_object(
            YamlKey::try_from(".etcd.auth.rbac.enabled")?,
            upgrade_values_file.path(),
        )?;
        yq.delete_object(
            YamlKey::try_from(".etcd.persistence.reclaimPolicy")?,
            upgrade_values_file.path(),
        )?;

        if let Some(auto_compaction_retention) = source_values.etcd_auto_compaction_retention() {
            yq.set_quoted_string_value(
                YamlKey::try_from(".etcd.autoCompactionRetention")?,
                auto_compaction_retention,
                upgrade_values_file.path(),
            )?;
        }

        if let Some(debug_logs) = source_values.etcd_deprecated_debug_logs() {
            yq.delete_object(
                YamlKey::try_from(".etcd.debug")?,
                upgrade_values_file.path(),
            )?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.image.debug")?,
                debug_logs,
                upgrade_values_file.path(),
            )?;
        }

        if let Some(etcd_port) = source_values.etcd_service_deprecated_port() {
            yq.delete_object(
                YamlKey::try_from(".etcd.service.port")?,
                upgrade_values_file.path(),
            )?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.service.ports.client")?,
                etcd_port,
                upgrade_values_file.path(),
            )?;

            {
                let init_containers_key = YamlKey::try_from(".base.initContainers.containers")?;

                yq.delete_object(init_containers_key.clone(), upgrade_values_file.path())?;

                for container in target_values.base_init_containers() {
                    let container_val = serde_json::to_string(container).context(
                        SerializeBaseInitContainersToJson {
                            object: container.clone(),
                        },
                    )?;
                    yq.append_to_array(
                        init_containers_key.clone(),
                        container_val,
                        upgrade_values_file.path(),
                    )?;
                }
            }

            {
                let init_core_containers_key =
                    YamlKey::try_from(".base.initCoreContainers.containers")?;

                yq.delete_object(init_core_containers_key.clone(), upgrade_values_file.path())?;

                for container in target_values.base_init_core_containers() {
                    let container_val = serde_json::to_string(container).context(
                        SerializeBaseInitCoreContainersToJson {
                            object: container.clone(),
                        },
                    )?;
                    yq.append_to_array(
                        init_core_containers_key.clone(),
                        container_val,
                        upgrade_values_file.path(),
                    )?;
                }
            }
        }

        if let Some(client_node_port) = source_values.etcd_deprecated_client_node_port() {
            yq.delete_object(
                YamlKey::try_from(".etcd.service.nodePorts.clientPort")?,
                upgrade_values_file.path(),
            )?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.service.nodePorts.client")?,
                client_node_port,
                upgrade_values_file.path(),
            )?;
        }

        if let Some(peer_node_port) = source_values
            .etcd_deprecated_peer_node_port()
            .filter(|p| !p.is_empty())
        {
            yq.delete_object(
                YamlKey::try_from(".etcd.service.nodePorts.peerPort")?,
                upgrade_values_file.path(),
            )?;
            yq.set_unquoted_value(
                YamlKey::try_from(".etcd.service.nodePorts.peer")?,
                peer_node_port,
                upgrade_values_file.path(),
            )?;
        }
    }

    // Special-case values for 2.13.0.
    if source_version.ge(&two_dot_o_rc_one) && source_version.lt(&TWO_DOT_THIRTEEN) {
        // The alloy configuration is owned by this chart, and it is not a value which users
        // are expected to customise. It gained a pod discovery selector which scopes each
        // alloy Pod to the Node it runs on, and a write-ahead log for the loki.write
        // component, neither of which would reach an upgraded release, because the merge
        // prefers the source's (older) value.
        yq.set_quoted_string_value(
            YamlKey::try_from(".alloy.alloy.configMap.content")?,
            target_values.alloy_config_map_content(),
            upgrade_values_file.path(),
        )?;

        // The pod discovery selector reads the Node's name from this environment variable.
        // Arrays are not merged, so the source's empty array wins over the target's. It is
        // replaced with the target's.
        {
            let alloy_extra_env_key = YamlKey::try_from(".alloy.alloy.extraEnv")?;

            yq.delete_object(alloy_extra_env_key.clone(), upgrade_values_file.path())?;

            for env_var in target_values.alloy_extra_env() {
                let env_var_val =
                    serde_json::to_string(env_var).context(SerializeAlloyExtraEnvToJson {
                        object: env_var.clone(),
                    })?;
                yq.append_to_array(
                    alloy_extra_env_key.clone(),
                    env_var_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // The loki.write component writes its write-ahead log to a sub-directory of alloy's
        // data directory. The data directory has to be moved to the path which the
        // write-ahead log's volume is mounted at.
        yq.set_quoted_string_value(
            YamlKey::try_from(".alloy.alloy.storagePath")?,
            target_values.alloy_storage_path(),
            upgrade_values_file.path(),
        )?;

        // The volume which backs the write-ahead log, and its mount. These are arrays too,
        // so the source's empty ones are replaced with the target's.
        {
            let alloy_extra_mounts_key = YamlKey::try_from(".alloy.alloy.mounts.extra")?;

            yq.delete_object(alloy_extra_mounts_key.clone(), upgrade_values_file.path())?;

            for mount in target_values.alloy_extra_mounts() {
                let mount_val =
                    serde_json::to_string(mount).context(SerializeAlloyExtraMountToJson {
                        object: mount.clone(),
                    })?;
                yq.append_to_array(
                    alloy_extra_mounts_key.clone(),
                    mount_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        {
            let alloy_extra_volumes_key = YamlKey::try_from(".alloy.controller.volumes.extra")?;

            yq.delete_object(alloy_extra_volumes_key.clone(), upgrade_values_file.path())?;

            for volume in target_values.alloy_controller_extra_volumes() {
                let volume_val =
                    serde_json::to_string(volume).context(SerializeAlloyExtraVolumeToJson {
                        object: volume.clone(),
                    })?;
                yq.append_to_array(
                    alloy_extra_volumes_key.clone(),
                    volume_val,
                    upgrade_values_file.path(),
                )?;
            }
        }

        // '.alloy.logging_config.walEnabled' is not set here. It is a new value, absent from
        // every source which this block covers, so the merge already picks up the target's
        // default, which is what a fresh install of the target gets too.
        // '.alloy.alloy.stabilityLevel' is not set here either. The chart sets it to the
        // alloy helm chart's own default, so the source and the target already agree on it,
        // and a user who has opted into experimental components keeps their value.
    }

    // The nats sub-chart was upgraded from the 0.x to the 2.x helm chart. The two charts don't
    // share their values, but they do share a few key names, e.g. '.nats.nameOverride' and
    // '.nats.reloader.enabled'. The merge prefers the source's values, so the 0.x chart's
    // defaults, which the source's values carry, override the target's ones for those, and the
    // 0.x chart's other values are left behind. The values which the target's nats chart needs,
    // e.g. the name override which the clients and the pod anti-affinity rely on, and the
    // disabled reloader, would be lost. Hence, the 0.x chart's values are deleted, and replaced
    // with the target's nats values.
    if source_values.nats_chart_is_v0() {
        yq.delete_object(YamlKey::try_from(".nats")?, upgrade_values_file.path())?;
        if let Some(target_nats_values) = target_values.nats_values() {
            let target_nats_values_json =
                serde_json::to_string(target_nats_values).context(SerializeNatsValuesToJson {
                    object: Box::new(target_nats_values.clone()),
                })?;
            yq.append_to_object(
                YamlKey::try_from(".nats")?,
                target_nats_values_json,
                upgrade_values_file.path(),
            )?;
        }

        // The cluster setup of the 0.x nats chart is carried over to the 2.x chart, where it lives
        // in '.nats.config.cluster'. The events stream's replica count, and how many nats pods the
        // anti-affinity needs nodes for, are derived from it. Not carrying it over would silently
        // change the replicas of a release which has a smaller cluster than the target's default.
        // The rest of the 0.x chart's values aren't carried over.
        if let Some(cluster_enabled) = source_values.nats_deprecated_cluster_enabled() {
            yq.set_unquoted_value(
                YamlKey::try_from(".nats.config.cluster.enabled")?,
                cluster_enabled,
                upgrade_values_file.path(),
            )?;
        }
        if let Some(cluster_replicas) = source_values.nats_deprecated_cluster_replicas() {
            yq.set_unquoted_value(
                YamlKey::try_from(".nats.config.cluster.replicas")?,
                cluster_replicas,
                upgrade_values_file.path(),
            )?;
        }

        // The eventing-aggregator's init container, which waits for nats to be reachable, connects
        // to the name of the nats Service, which has changed. Arrays are not merged, so the
        // source's array wins over the target's. It is replaced with the target's.
        let aggregator_init_containers_key =
            YamlKey::try_from(".eventing.aggregator.initContainers.containers")?;

        yq.delete_object(
            aggregator_init_containers_key.clone(),
            upgrade_values_file.path(),
        )?;

        for container in target_values.eventing_aggregator_init_containers() {
            let container_val = serde_json::to_string(container).context(
                SerializeEventingAggregatorInitContainersToJson {
                    object: container.clone(),
                },
            )?;
            yq.append_to_array(
                aggregator_init_containers_key.clone(),
                container_val,
                upgrade_values_file.path(),
            )?;
        }
    }

    // The loki chart's minio dependency chart pulls its container images from the openebs
    // mirror on docker.io, instead of from quay.io/minio. The source's values carry the minio
    // chart's older default image repositories, and the merge prefers these over the target's.
    // They are replaced with the target's, unless the user has customised them, e.g. to pull
    // from a private registry. The image tags are left as they are, because the mirror has the
    // images for the minio chart's default image tags.
    let minio_image_repo_to_replace = "quay.io/minio/minio";
    if source_values
        .loki_minio_image_repo()
        .eq(minio_image_repo_to_replace)
        && !target_values.loki_minio_image_repo().is_empty()
        && target_values
            .loki_minio_image_repo()
            .ne(minio_image_repo_to_replace)
    {
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki.minio.image.repository")?,
            target_values.loki_minio_image_repo(),
            upgrade_values_file.path(),
        )?;
    }
    let minio_mc_image_repo_to_replace = "quay.io/minio/mc";
    if source_values
        .loki_minio_mc_image_repo()
        .eq(minio_mc_image_repo_to_replace)
        && !target_values.loki_minio_mc_image_repo().is_empty()
        && target_values
            .loki_minio_mc_image_repo()
            .ne(minio_mc_image_repo_to_replace)
    {
        yq.set_quoted_string_value(
            YamlKey::try_from(".loki.minio.mcImage.repository")?,
            target_values.loki_minio_mc_image_repo(),
            upgrade_values_file.path(),
        )?;
    }

    // Default options.
    // Image tag is set because the high_priority file is the user's source options file.
    // The target's image tag needs to be set for PRODUCT upgrade.
    yq.set_quoted_string_value(
        YamlKey::try_from(".image.tag")?,
        target_values.image_tag(),
        upgrade_values_file.path(),
    )?;
    if let Some(init_containers_image) = target_values.base_init_containers_image() {
        yq.set_quoted_string_value(
            YamlKey::try_from(".base.initContainers.image.name")?,
            init_containers_image.name(),
            upgrade_values_file.path(),
        )?;
        yq.set_quoted_string_value(
            YamlKey::try_from(".base.initContainers.image.tag")?,
            init_containers_image.tag(),
            upgrade_values_file.path(),
        )?;
    }

    // The CSI sidecar images need to always be the versions set on the chart by default.
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.provisionerTag")?,
        target_values.csi_provisioner_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.attacherTag")?,
        target_values.csi_attacher_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.snapshotterTag")?,
        target_values.csi_snapshotter_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.snapshotControllerTag")?,
        target_values.csi_snapshot_controller_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.registrarTag")?,
        target_values.csi_node_driver_registrar_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".csi.image.resizerTag")?,
        target_values.csi_resizer_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".localpv-provisioner.localpv.image.tag")?,
        target_values.localpv_provisioner_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".localpv-provisioner.helperPod.image.tag")?,
        target_values.localpv_helper_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".etcd.image.repository")?,
        target_values.etcd_image_repo(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".etcd.image.tag")?,
        target_values.etcd_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".etcd.volumePermissions.image.tag")?,
        target_values.etcd_vol_permissions_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".preUpgradeHook.image.repository")?,
        target_values.pre_upgrade_hook_image_repo(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".preUpgradeHook.image.tag")?,
        target_values.pre_upgrade_hook_image_tag(),
        upgrade_values_file.path(),
    )?;
    yq.set_quoted_string_value(
        YamlKey::try_from(".etcd.volumePermissions.image.repository")?,
        target_values.etcd_vol_permissions_image_repo(),
        upgrade_values_file.path(),
    )?;

    // Disable CRD installation in case they already exist using helm values.
    safe_crd_install(upgrade_values_file.path(), &yq).await?;

    // helm upgrade .. --set image.tag=<version> --set image.repoTags.controlPlane= --set
    // image.repoTags.dataPlane= --set image.repoTags.extensions=

    Ok(upgrade_values_file)
}

/// Converts config.lokiAddress and config.snippets.extraClientConfigs from the promtail helm chart
/// v3.11.0 to config.clients[] which is compatible with promtail helm chart v6.13.1.
fn loki_address_to_clients(
    source_values: &CoreValues,
    upgrade_values_filepath: &Path,
    yq: &YqV4,
) -> Result<()> {
    let promtail_config_clients_yaml_key =
        YamlKey::try_from(".loki-stack.promtail.config.clients")?;
    // Delete existing array, if any. The merge_files() should have added it with the default value
    // set.
    yq.delete_object(
        promtail_config_clients_yaml_key.clone(),
        upgrade_values_filepath,
    )?;
    let loki_address = source_values.loki_stack_promtail_loki_address();
    let promtail_config_client = PromtailConfigClient::with_url(loki_address);
    // Serializing to JSON, because the yq command requires the input in JSON.
    let promtail_config_client = serde_json::to_string(&promtail_config_client).context(
        SerializePromtailConfigClientToJson {
            object: promtail_config_client,
        },
    )?;
    yq.append_to_array(
        promtail_config_clients_yaml_key,
        promtail_config_client,
        upgrade_values_filepath,
    )?;
    // Merge the extraClientConfigs from the promtail v3.11.0 chart to the v6.13.1 chart's
    // config.clients block. Ref: https://github.com/grafana/helm-charts/issues/1214
    // Ref: https://github.com/grafana/helm-charts/pull/1425
    if !source_values.promtail_extra_client_configs().is_empty() {
        // Converting the YAML to a JSON because the yq command requires the object input as a JSON.
        let promtail_extra_client_config: serde_json::Value = serde_yaml::from_str(
            source_values.promtail_extra_client_configs(),
        )
        .context(DeserializePromtailExtraConfig {
            config: source_values.promtail_extra_client_configs().to_string(),
        })?;
        let promtail_extra_client_config = serde_json::to_string(&promtail_extra_client_config)
            .context(SerializePromtailExtraConfigToJson {
                config: promtail_extra_client_config,
            })?;

        yq.append_to_object(
            YamlKey::try_from(".loki-stack.promtail.config.clients[0]")?,
            promtail_extra_client_config,
            upgrade_values_filepath,
        )?;
    }

    // Cleanup config.snippets.extraClientConfig from the promtail chart.
    yq.delete_object(
        YamlKey::try_from(".loki-stack.promtail.config.snippets.extraClientConfigs")?,
        upgrade_values_filepath,
    )?;

    // Cleanup config.lokiAddress from the promtail chart.
    yq.delete_object(
        YamlKey::try_from(".loki-stack.promtail.config.lokiAddress")?,
        upgrade_values_filepath,
    )?;

    Ok(())
}

/// Use pre-defined helm chart templating to disable CRD installation if they already exist.
async fn safe_crd_install(upgrade_values_filepath: &Path, yq: &YqV4) -> Result<()> {
    let mut crd_set_to_helm_toggle: HashMap<Vec<&str>, YamlKey> = HashMap::new();
    // These 3 CRDs usually exist together.
    crd_set_to_helm_toggle.insert(
        vec![
            "volumesnapshotclasses.snapshot.storage.k8s.io",
            "volumesnapshotcontents.snapshot.storage.k8s.io",
            "volumesnapshots.snapshot.storage.k8s.io",
        ],
        YamlKey::try_from(".crds.csi.volumeSnapshots.enabled")?,
    );
    crd_set_to_helm_toggle.insert(
        vec!["jaegers.jaegertracing.io"],
        YamlKey::try_from(".crds.jaeger.enabled")?,
    );

    let all_crd_names: Vec<String> = KubeClient::list_crds_metadata()
        .await?
        .into_iter()
        .map(|crd| crd.name_unchecked())
        .collect();

    for (crd_set, helm_toggle) in crd_set_to_helm_toggle.into_iter() {
        // Uses an OR logical check to disable set installation, i.e. disable if
        // at least one exists. Does not make sure if all exist.
        if all_crd_names
            .iter()
            .any(|name| crd_set.contains(&name.as_str()))
        {
            yq.set_unquoted_value(helm_toggle, false, upgrade_values_filepath)?
        }
    }

    Ok(())
}
