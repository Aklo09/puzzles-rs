/*
 * undead.c with a stable sort. Undead sorts its paths by a key with ties, which
 * libc's qsort leaves in a different order on each system, so C's puzzles would
 * differ too. The port keeps ties in order, as glibc does; so does this build.
 */

#include <stdlib.h>
#include <string.h>

static void stable_qsort(void *base, size_t count, size_t size,
                         int (*cmp)(const void *, const void *))
{
    char *items = base;
    char *item = malloc(size);
    size_t i, j;

    if (!item)
        abort();
    for (i = 1; i < count; i++) {
        memcpy(item, items + i * size, size);
        for (j = i; j > 0 && cmp(items + (j - 1) * size, item) > 0; j--)
            memcpy(items + j * size, items + (j - 1) * size, size);
        memcpy(items + j * size, item, size);
    }
    free(item);
}

#define qsort stable_qsort
#include "undead.c"
