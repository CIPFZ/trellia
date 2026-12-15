// G3.7 离线 Darwin 观察器，沿用 E3 events.c 的两级命名空间做法。
// 额外记录 malloc_size 得到的可用块大小，便于按区段计算存活字节。
// 只记录可执行文件链接单元内的请求，不读写用户存储。输出不经 stdio 缓冲。
#include <malloc/malloc.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#ifdef ORIGIN
void *original_malloc(size_t n) { return malloc(n); }
void *original_calloc(size_t n, size_t s) { return calloc(n, s); }
void *original_realloc(void *p, size_t n) { return realloc(p, n); }
void original_free(void *p) { free(p); }
int original_aligned(void **p, size_t a, size_t n) { return posix_memalign(p, a, n); }
#else
extern void *original_malloc(size_t);
extern void *original_calloc(size_t, size_t);
extern void *original_realloc(void *, size_t);
extern void original_free(void *);
extern int original_aligned(void **, size_t, size_t);

static __thread int busy;

// A 请求字节 可用字节；F 0 可用字节。
static void emit(char kind, size_t req, size_t real) {
    if (busy) return;
    busy = 1;
    char buf[64];
    int n = snprintf(buf, sizeof buf, "%c%zu %zu\n", kind, req, real);
    if (n > 0) write(1, buf, (size_t)n);
    busy = 0;
}
void *malloc(size_t n) {
    void *p = original_malloc(n);
    if (p) emit('A', n, malloc_size(p));
    return p;
}
void *calloc(size_t n, size_t s) {
    void *p = original_calloc(n, s);
    if (p) emit('A', n * s, malloc_size(p));
    return p;
}
void *realloc(void *p, size_t n) {
    size_t old = p ? malloc_size(p) : 0;
    void *q = original_realloc(p, n);
    if (q) {
        if (p) emit('F', 0, old);
        emit('A', n, malloc_size(q));
    }
    return q;
}
void free(void *p) {
    if (p) emit('F', 0, malloc_size(p));
    original_free(p);
}
int posix_memalign(void **p, size_t a, size_t n) {
    int r = original_aligned(p, a, n);
    if (!r) emit('A', n, malloc_size(*p));
    return r;
}
#endif
