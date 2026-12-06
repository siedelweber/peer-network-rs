# Persistent oracle reading mock

**Section (Mock)** · `sec:oracle:mock` The pn-oracle-mock package is a development-only facade over the host storage owner's closed PostgreSQL operations. It carries no oracle implementation, raw client, SQL or production dependency path.

**Definition (Supported contracts)** · `def:oracle:mock` Mock-state and mock-values are the supported local contracts. The complete oracle four-comparison contract, real source establishment and production consumer fork remain held because the corresponding operands, adapters and admitted result interface are not supplied by this mock.

**Section (Claims)** · `sec:oracle:claims` The service suite owns this facade's mock-state and mock-values evidence. It is not a real-oracle conformance claim.
