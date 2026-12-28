// Loaded before the C library: a folder called slow-disk is on a disk that never answers.
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void wait_for(const char *path) {
    while (path && strstr(path, "slow-disk/")) pause();
}

DIR *opendir(const char *path) {
    while (strstr(path, "slow-disk")) pause();
    DIR *(*real)(const char *) = dlsym(RTLD_NEXT, "opendir");
    return real(path);
}

int statx(int folder, const char *restrict path, int flags, unsigned mask, struct statx *restrict out) {
    wait_for(path);
    int (*real)(int, const char *, int, unsigned, struct statx *) = dlsym(RTLD_NEXT, "statx");
    return real(folder, path, flags, mask, out);
}
