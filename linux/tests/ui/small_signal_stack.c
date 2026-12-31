// Loaded before the C library: the stack that Rust gives to the signals has room for one of them, as on a
// processor with very large registers.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <signal.h>
#include <sys/auxv.h>

int sigaltstack(const stack_t *restrict new, stack_t *restrict old) {
    int (*real)(const stack_t *, stack_t *) = dlsym(RTLD_NEXT, "sigaltstack");
    size_t one = getauxval(AT_MINSIGSTKSZ) + 2048;
    if (!new || new->ss_flags & SS_DISABLE || new->ss_size <= one) return real(new, old);
    stack_t small = *new;
    small.ss_size = one;
    return real(&small, old);
}
