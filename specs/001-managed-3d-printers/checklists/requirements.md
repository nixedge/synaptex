# Requirements checklist

- [x] User stories have independent acceptance scenarios and priorities.
- [x] General isolation is separate from optional capabilities.
- [x] IPv4/IPv6, router input, same-subnet limits, and connection state are covered.
- [x] Reservation, DNS, inventory, and observed connectivity are distinguished.
- [x] No unverified native ports or permanent update grants are assumed.
- [x] Deployed network details are an explicit dependency.
- [x] Success criteria require integration evidence, not only unit tests.
- [x] Stateful CLI registration owns printer identity, profile, managed allocation and permissions; shared network context remains deployment configuration.
- [x] The Rinkhals printing profile has explicit ports and independent optional camera/admin capabilities, with an upstream reference.
- [x] Allocation conflicts, retries, concurrent policy changes, generic-to-printer transitions and failed application have acceptance requirements.
- [x] Reconcile plan, data model, contracts and tasks with the 2026-12-28 specification revision before implementation. T015–T019 and the updated validation record cover the stateful CLI extension; T014 remains external.
- [x] Printer registration/restoration needs no deployment file, device list or allocation-verification flag. Shared router defaults are explicit and unambiguous; exclusions protect all device types.
- [x] Existing persisted policy is retained; missing legacy client permissions migrate with no grants, keeping identity and allocation.
