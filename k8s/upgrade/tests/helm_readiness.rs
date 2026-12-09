//! Run against a disposable Kubernetes cluster with helm and kubectl on PATH:
//! cargo test -p upgrade --test helm_readiness -- --ignored --nocapture

use std::{fs, process::Command, time::SystemTime};
use upgrade::helm::client::HelmReleaseClient;

struct TestRelease {
    namespace: String,
}

impl Drop for TestRelease {
    fn drop(&mut self) {
        let _ = Command::new("helm")
            .args(["uninstall", "readiness", "-n", &self.namespace])
            .output();
        let _ = Command::new("kubectl")
            .args(["delete", "namespace", &self.namespace, "--wait=false"])
            .output();
    }
}

fn run(command: &str, args: &[&str]) {
    let output = Command::new(command).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{command} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
#[ignore = "requires a disposable Kubernetes cluster, helm and kubectl"]
async fn upgrade_rejects_an_unready_deployment() {
    let suffix = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let namespace = format!("mayastor-upgrade-wait-{suffix}");
    run("kubectl", &["create", "namespace", &namespace]);
    let release = TestRelease { namespace };
    let chart = tempfile::tempdir().unwrap();
    fs::create_dir(chart.path().join("templates")).unwrap();
    fs::write(
        chart.path().join("Chart.yaml"),
        "apiVersion: v2\nname: readiness\nversion: 0.1.0\n",
    )
    .unwrap();
    fs::write(
        chart.path().join("values.yaml"),
        "image: registry.k8s.io/pause:3.10\n",
    )
    .unwrap();
    fs::write(
        chart.path().join("templates/deployment.yaml"),
        r#"apiVersion: apps/v1
kind: Deployment
metadata:
  name: readiness
spec:
  replicas: 1
  selector:
    matchLabels:
      app: readiness
  template:
    metadata:
      labels:
        app: readiness
    spec:
      containers:
        - name: pause
          image: {{ .Values.image | quote }}
          imagePullPolicy: IfNotPresent
"#,
    )
    .unwrap();
    run(
        "helm",
        &[
            "install",
            "readiness",
            chart.path().to_str().unwrap(),
            "-n",
            &release.namespace,
            "--wait",
            "--timeout",
            "90s",
        ],
    );
    let client = HelmReleaseClient::builder()
        .with_namespace(&release.namespace)
        .with_storage_driver("secret".to_string())
        .build()
        .unwrap();

    // A healthy release can still be upgraded successfully.
    client
        .upgrade("readiness", chart.path(), Some(vec!["--timeout", "15s"]))
        .await
        .expect("A healthy deployment must upgrade successfully");

    // A successful API update is insufficient: the new pod cannot pull this image.
    let result = client
        .upgrade(
            "readiness",
            chart.path(),
            Some(vec![
                "--set",
                "image=mayastor-test.invalid/missing/pause:does-not-exist",
                "--timeout",
                "15s",
            ]),
        )
        .await;
    let rollout = Command::new("kubectl")
        .args([
            "rollout",
            "status",
            "deployment/readiness",
            "-n",
            &release.namespace,
            "--timeout=5s",
        ])
        .output()
        .unwrap();
    assert!(
        !rollout.status.success(),
        "The intentionally unavailable image unexpectedly completed its rollout"
    );
    let pods = Command::new("kubectl")
        .args(["get", "pods", "-n", &release.namespace, "-o", "json"])
        .output()
        .unwrap();
    println!(
        "Pod state after upgrade: {}",
        String::from_utf8_lossy(&pods.stdout)
    );
    assert!(
        result.is_err(),
        "Upgrade returned success although the new deployment image cannot be pulled"
    );
    println!("Upgrade correctly rejected unavailable deployment: {result:?}");
}
