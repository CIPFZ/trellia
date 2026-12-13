// Offline Darwin probe only. The dylib binds to libSystem via the Mach-O
// two-level namespace. No injected libraries or process-wide hook installation.
// The executable's link unit records requests, never dereferences user storage.
#include <stdio.h>
#include <stdlib.h>

#ifdef ORIGIN
void *original_malloc(size_t n) { return malloc(n); }
void *original_calloc(size_t n, size_t s) { return calloc(n, s); }
void *original_realloc(void *p, size_t n) { return realloc(p, n); }
void original_free(void *p) { free(p); }
int original_aligned(void **p, size_t a, size_t n) {
    return posix_memalign(p, a, n);
}
#else
extern void *original_malloc(size_t);
extern void *original_calloc(size_t, size_t);
extern void *original_realloc(void *, size_t);
extern void original_free(void *);
extern int original_aligned(void **, size_t, size_t);

void *malloc(size_t n) {
    printf("M%zu\n", n);
    return original_malloc(n);
}
void *calloc(size_t n, size_t s) {
    printf("C%zu\n", n * s);
    return original_calloc(n, s);
}
void *realloc(void *p, size_t n) {
    printf("R%zu\n", n);
    return original_realloc(p, n);
}
void free(void *p) {
    if (p) puts("F");
    original_free(p);
}
int posix_memalign(void **p, size_t a, size_t n) {
    printf("A%zu\n", n);
    return original_aligned(p, a, n);
}
#endif
