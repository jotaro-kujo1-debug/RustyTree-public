# CRIU

- URL: https://github.com/checkpoint-restore/criu
- License: GPL-2.0-only project; lib/ LGPL-2.1; images/ MIT Expat
- Status: pattern_only
- Mapping: ContainerRuntime checkpoint pattern; invoke separate process
- Blocker: Linux tasks only, no Windows semantics; parasite injection; GPU state not checkpointable plain
- Pieces: freeze process tree ptrace seize, dump memory/fds/threads to images, restore via restorer blob sigreturn, TCP socket state libsoccr
- Jobs: Linux-side membrane checkpoint pattern, verifier farm portable ref shape
