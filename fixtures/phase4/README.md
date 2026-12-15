# Phase 4 Test Fixtures

`framing-cases.json` contains shared P4-0 reference cases for reconstruction/replay tests:

- mixed CRLF/LF/NONE framing with an empty line;
- empty file;
- empty-lines-only file;
- Unicode/spacing/repeated payload without normalization.

Bytes are hex-encoded so Git line-ending normalization cannot alter fixtures. `frames` define expected physical ordering, offsets, line/record indices, terminators and byte counts. No manifest hash/replay ID golden vectors are present yet: those are generated from the P4-4 canonical implementation, reviewed and pinned in tests per the implementation plan; never invented.

Additional eligibility/corruption scenarios are described in `docs/phase4/test-matrix.md` and implemented with temporary SQLite stores in the corresponding test steps. No SQLite database fixtures are committed to the repository.
