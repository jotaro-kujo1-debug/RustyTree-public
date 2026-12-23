/* reg_win.h — real registry lookup/set for the Windows guest. */
#ifndef REG_WIN_H
#define REG_WIN_H
#include "seat_core.h"
int32_t reg_win_lookup(void *ctx, enum seat_hive hive,
                       const char *subkey, const char *value_name,
                       uint8_t *out, size_t out_cap, size_t *out_len);
int32_t reg_win_set(void *ctx, enum seat_hive hive,
                    const char *subkey, const char *value_name,
                    uint32_t type, const uint8_t *data,
                    size_t data_len);
int32_t reg_win_enum(void *ctx, enum seat_hive hive,
                     const char *subkey, uint32_t kind,
                     uint32_t index, char *name, size_t name_cap,
                     size_t *name_len, uint32_t *type,
                     uint8_t *data, size_t data_cap,
                     size_t *data_len);
#endif
