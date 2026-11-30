# Oracle reading · `spec:oracle:concept`

Was the oracle read correctly in the values this epoch commits to? This reading compares an epoch with a position in a supplied vector of commitments and mappings; it defines no closure, uses no closure verdict and inspects no chain object.

**Rule (Reading operands)** · `rule:oracle:epoch-admission` Let V be the supplied vector of entries (w, (G, K)), and E the supplied epoch to be read at position i. A contract error is not a value of V. Use G and K from entry i, with their common asset domain T; for the carried use let c be the word of entry i+1. Before carriage, use the proposed next word as c at the end of the vector. If V has no entry i there is no reading; after carriage, a missing entry i+1 leaves no carried commitment and no reading. Q is the acts supplied by E's acts document under (`def:actepoch:acts`); A is the act-identity catalogue supplied in its entering state under (`def:actepoch:public-support`). Acts new to the catalogue means Q minus A, using the supplied identities. An Actor name opens to an asset when the supplied Actor document has that name under (`def:identity:actor-document-recipe`) and its asset field names that asset.

The declaration-opening operation is the digest recipe owed by (`def:devnet:wire-key`) under (`open:identity:platform-hash-dossiers`). Let P denote the conjunction of the four comparisons below. Until that recipe and its operation are selected, Authority and therefore P remain held for an epoch with acts new to the catalogue; without such acts Authority holds vacuously. Neither an opaque model digest nor the historical recipe supplies the missing selection.

The four comparisons below take the forms of their operands as given. Document well-formedness, completeness and calculation, signature verification, the frame's domain and catalogue truth are closure checks, neither required nor implied here.

Write that predicate as P(G, K, E, c); the commitment is valid under this reading exactly when P holds. It needs only entry i's mappings and the next word, selected as above, not the rest of V. A proposed word is not a carried entry, and a false comparison changes neither V nor the status of another epoch.

**Invariant (Order and commitment)** · `inv:oracle:order` The commitment c equals the name of E's root document under (`def:identity:common-document-recipes`) and is not all zero. Equality binds the supplied epoch root to those bytes without judging its calculation.

**Invariant (Frame agreement)** · `inv:oracle:frame` For every entry of E's supplied frame under (`def:actepoch:frame`), its Actor name opens to an asset a in T and its raw cumulative burn amount equals G(a). This compares the supplied entries without deciding their domain or how the epoch uses their amounts. The mapped burns are nonnegative whole numbers in the burn asset's minimal units under (`rule:lineage:burn-reading`); their comparison with the supplied frame integer is exact integer equality, without scaling or rounding. The conditional representability argument is (`arg:identity:frame-amount-range`); it supplies no closure premise.

**Invariant (Authority of acts new to the catalogue)** · `inv:oracle:authority` For each act in Q minus A, its recorded author opens to an asset a in T and the digest of its witnessed-act record's signing key under the selected declaration-opening operation belongs to K(a). This establishes recorded-key membership, not approval of the act or author name.

**Invariant (Name uniqueness)** · `inv:oracle:naming` Each recorded author in A and Q minus A opens to an asset in T, and no two distinct such names open to the same asset. This compares E's asserted names, not catalogue truth or name continuity with another epoch.
