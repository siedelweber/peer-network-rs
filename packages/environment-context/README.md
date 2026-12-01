# Environment context · `guide:environment:context`

This library holds the host-environment selection and the values bound to it under (`[PEERNETWORK-rule:observe:environment-context]`). Denied values format and serialize as the fixed withheld marker without invoking the value's formatter or serializer. Operational borrowing does not grant observation.

The optional parse feature supplies the shared option and full-command parser. Only successful parsing reaches private process completion; failed parsing leaves the decision uncompleted, and the first completed decision is retained. cli-common owns dispatch and error presentation. Its preparation ticket is the only production caller today; another successful caller with the parse feature can fix the process decision first and requires review under (`[PEERNETWORK-rule:observe:environment-context]`).

The test-support feature supplies an isolated allowed-selection witness under (`[PEERNETWORK-rule:testing:confidence]`). It does not complete or reset the process decision. No normal or build edge and no production feature enables it; package-scoped production selections omit it. The library owns no logger, secret carrier, command result or domain value.
