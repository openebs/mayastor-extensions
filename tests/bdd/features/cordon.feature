Feature: Cordon

  Background:
    Given a 2-worker node kind kubernetes cluster

  # From v2.8.0 to v2.9.1 agent-core may panic when it has to sort more than 20 pools to place a replica:
  # https://github.com/openebs/mayastor/issues/1885
  Scenario: Cordoning a node when there are too many pools to sort
    Given the mayastor 2.8.0 helm chart is installed
    And all io-engine nodes shall be listed by kubectl-mayastor
    And 12 DiskPools of different sizes are created on each node
    When PVCs are created until one fails because agent-core panicked when sorting the pools
    Then new PVCs shall fail in the same way
    When a node is cordoned by kubectl-mayastor
    Then new PVCs shall become bound
