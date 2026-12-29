/// The registry an image reference with no registry host resolves to.
pub const DEFAULT_IMAGE_REGISTRY: &str = "docker.io";

/// The registry and repository namespace of a container image reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageReference {
    registry: String,
    namespace: String,
}

impl ImageReference {
    /// Create from a registry and a namespace. The namespace may be empty.
    pub fn new(registry: impl Into<String>, namespace: impl Into<String>) -> Self {
        Self {
            registry: registry.into(),
            namespace: namespace.into(),
        }
    }

    /// Parse the registry and namespace of an image reference, dropping the name, tag and digest.
    /// The first segment is the registry if it is `localhost` or contains a `.` or `:`, as
    /// container runtimes decide it. Otherwise the registry is `docker.io`.
    ///
    /// ```text
    /// docker.io/openebs/x:v1         -> ("docker.io", "openebs")
    /// ghcr.io/org/project/dev/x:v1   -> ("ghcr.io", "org/project/dev")
    /// registry.lan:5000/x:v1         -> ("registry.lan:5000", "")
    /// openebs/x:v1                   -> ("docker.io", "openebs")
    /// ```
    pub fn parse(image: &str) -> Option<Self> {
        let mut segments: Vec<&str> = image.split('/').collect();
        segments.pop();
        let first = *segments.first()?;
        if first == "localhost" || first.contains('.') || first.contains(':') {
            Some(Self::new(first, segments[1..].join("/")))
        } else {
            Some(Self::new(DEFAULT_IMAGE_REGISTRY, segments.join("/")))
        }
    }

    /// Replace the registry and/or the namespace, where set.
    pub fn with_overrides(mut self, registry: Option<String>, namespace: Option<String>) -> Self {
        if let Some(registry) = registry {
            self.registry = registry;
        }
        if let Some(namespace) = namespace {
            self.namespace = namespace;
        }
        self
    }

    /// The registry.
    pub fn registry(&self) -> &str {
        self.registry.as_str()
    }

    /// The namespace, which may be empty.
    pub fn namespace(&self) -> &str {
        self.namespace.as_str()
    }

    /// The reference of the image `name:tag` in this registry and namespace.
    pub fn image(&self, name: &str, tag: &str) -> String {
        if self.namespace.is_empty() {
            format!("{}/{name}:{tag}", self.registry)
        } else {
            format!("{}/{}/{name}:{tag}", self.registry, self.namespace)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_parse(image: &str, registry: &str, namespace: &str) {
        assert_eq!(
            ImageReference::parse(image),
            Some(ImageReference::new(registry, namespace)),
            "image: {image}"
        );
    }

    #[test]
    fn parses_a_registry_and_namespace() {
        assert_parse("docker.io/openebs/x:v1", "docker.io", "openebs");
        assert_parse("ghcr.io/org/project/dev/x:v1", "ghcr.io", "org/project/dev");
        assert_parse(
            "harbor.example.com/proxy/openebs/x@sha256:abcd",
            "harbor.example.com",
            "proxy/openebs",
        );
    }

    #[test]
    fn parses_a_registry_serving_from_its_root() {
        assert_parse("mirror.example.com/x:v1", "mirror.example.com", "");
        assert_parse("registry.lan:5000/x:v1", "registry.lan:5000", "");
        assert_parse("localhost:5000/x:v1", "localhost:5000", "");
        assert_parse("localhost/x:v1", "localhost", "");
    }

    #[test]
    fn defaults_the_registry() {
        assert_parse("openebs/x:v1", DEFAULT_IMAGE_REGISTRY, "openebs");
        assert_parse("org/project/x:v1", DEFAULT_IMAGE_REGISTRY, "org/project");
    }

    #[test]
    fn refuses_a_bare_name() {
        assert_eq!(ImageReference::parse("x:v1"), None);
        assert_eq!(ImageReference::parse(""), None);
    }

    #[test]
    fn applies_overrides() {
        let image = ImageReference::new("ghcr.io", "org/dev");
        assert_eq!(
            image
                .clone()
                .with_overrides(Some("mirror.lan".into()), None),
            ImageReference::new("mirror.lan", "org/dev")
        );
        assert_eq!(
            image.with_overrides(None, Some(String::new())),
            ImageReference::new("ghcr.io", "")
        );
    }

    #[test]
    fn rebuilds_the_reference_it_parsed() {
        for image in [
            "docker.io/openebs/x:v1",
            "ghcr.io/org/project/dev/x:v1",
            "mirror.example.com/x:v1",
            "registry.lan:5000/x:v1",
        ] {
            let parsed = ImageReference::parse(image).unwrap();
            assert_eq!(parsed.image("x", "v1"), image);
        }
    }
}
