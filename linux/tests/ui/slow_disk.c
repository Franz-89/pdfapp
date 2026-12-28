// Loaded before the C library: a folder called slow-disk is on a disk that never answers.
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <string.h>
#include <unistd.h>

DIR *opendir(const char *path) {
    while (strstr(path, "slow-disk")) pause();
    DIR *(*real)(const char *) = dlsym(RTLD_NEXT, "opendir");
    return real(path);
}
