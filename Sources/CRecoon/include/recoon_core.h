// The engine in core/, as C sees it. See core/portable/lib.rs.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct RecoonEngine RecoonEngine;
typedef struct {
    uint32_t width;
    uint32_t height;
    bool hevc;
    uint64_t bits_per_second;
} RecoonPlan;

RecoonPlan recoon_plan(uint32_t width, uint32_t height, uint32_t fps);
RecoonEngine *recoon_new(void);
void recoon_free(RecoonEngine *e);
void recoon_begin(RecoonEngine *e, uint64_t t);
void recoon_pause(RecoonEngine *e, uint64_t t);
void recoon_resume(RecoonEngine *e, uint64_t t);
uint64_t recoon_elapsed(const RecoonEngine *e, uint64_t t);
bool recoon_map(const RecoonEngine *e, uint64_t t, uint64_t *out);
void recoon_add(RecoonEngine *e, size_t source, const float *samples, size_t count, uint64_t at);
uint64_t recoon_position(const RecoonEngine *e);
size_t recoon_take(RecoonEngine *e, uint64_t frame, float *out, size_t room);
