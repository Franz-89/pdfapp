// Loaded before libadwaita: says when a dialog that was shown is no longer in memory.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>

void g_object_weak_ref(void *object, void (*gone)(void *, void *), void *data);

static void gone(void *data, void *object) { fprintf(stderr, "dialog gone\n"); }

void adw_dialog_present(void *dialog, void *parent) {
    void (*real)(void *, void *) = dlsym(RTLD_NEXT, "adw_dialog_present");
    g_object_weak_ref(dialog, gone, NULL);
    real(dialog, parent);
}
