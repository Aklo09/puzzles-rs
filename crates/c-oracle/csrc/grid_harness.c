/*
 * grid_harness.c: gives the grids of grid.c to Rust as plain numbers, so that
 * the C structs and their pointers need no counterpart there.
 */

#include "puzzles.h"
#include "grid.h"

static int index_or_outside(const grid_face *f)
{
    return f ? f->index : -1;
}

/*
 * All of a grid, as a list whose length goes to *len. The caller frees it.
 *
 * It has the numbers of faces, edges and dots, the tile size and the bounds.
 * Then for each face its order, dots and edges; for each edge its dots and
 * faces; and for each dot its place, order, edges and faces. The outside is -1.
 */
int *oracle_grid_dump(const grid *g, int *len)
{
    int i, j, n = 8, *out, *p;

    for (i = 0; i < g->num_faces; i++)
        n += 1 + 2 * g->faces[i]->order;
    n += 4 * g->num_edges;
    for (i = 0; i < g->num_dots; i++)
        n += 3 + 2 * g->dots[i]->order;

    out = p = snewn(n, int);
    *p++ = g->num_faces;
    *p++ = g->num_edges;
    *p++ = g->num_dots;
    *p++ = g->tilesize;
    *p++ = g->lowest_x;
    *p++ = g->lowest_y;
    *p++ = g->highest_x;
    *p++ = g->highest_y;
    for (i = 0; i < g->num_faces; i++) {
        const grid_face *f = g->faces[i];
        *p++ = f->order;
        for (j = 0; j < f->order; j++)
            *p++ = f->dots[j]->index;
        for (j = 0; j < f->order; j++)
            *p++ = f->edges[j]->index;
    }
    for (i = 0; i < g->num_edges; i++) {
        const grid_edge *e = g->edges[i];
        *p++ = e->dot1->index;
        *p++ = e->dot2->index;
        *p++ = index_or_outside(e->face1);
        *p++ = index_or_outside(e->face2);
    }
    for (i = 0; i < g->num_dots; i++) {
        const grid_dot *d = g->dots[i];
        *p++ = d->x;
        *p++ = d->y;
        *p++ = d->order;
        for (j = 0; j < d->order; j++)
            *p++ = d->edges[j]->index;
        for (j = 0; j < d->order; j++)
            *p++ = index_or_outside(d->faces[j]);
    }
    *len = n;
    return out;
}

/* The centre of the largest circle in a face, and the circle's radius. */
double oracle_grid_incentre(grid *g, int face, int *x, int *y)
{
    grid_face *f = g->faces[face];
    grid_find_incentre(f);
    *x = f->ix;
    *y = f->iy;
    return f->iradius;
}

/* The index of the edge nearest to a point, or -1. */
int oracle_grid_nearest_edge(grid *g, int x, int y)
{
    const grid_edge *e = grid_nearest_edge(g, x, y);
    return e ? e->index : -1;
}
