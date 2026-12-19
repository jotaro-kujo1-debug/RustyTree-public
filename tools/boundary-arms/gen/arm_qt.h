// GENERATED from schema/arm.capnp by codegen.py - do not edit

#pragma once
#include <cstdint>
#include <cstring>
// Qt-independent core so g++ -fsyntax-only proves the header shape;
// real build wraps this in QObject with Q_INVOKABLE sendArm().
struct ArmHeader { char magic[4]; uint16_t version; uint16_t door;
                   uint64_t seq; uint64_t epoch; uint32_t name_len; uint32_t payload_len; };
static_assert(sizeof(ArmHeader) == 32, "arm header layout");
