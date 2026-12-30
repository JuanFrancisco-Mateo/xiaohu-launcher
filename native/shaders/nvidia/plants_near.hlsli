#ifndef XIAOHU_PLANTS_NEAR_INCLUDED
#define XIAOHU_PLANTS_NEAR_INCLUDED

// How far the ground's plants are drawn, if the player says so (`XIAOHU_NATIVE_GRASS_NEAR`). The title has no such thing on this console: its
// setting for it is written and read by nobody. Built with XIAOHU_PLANTS_NEAR (`near` in programs.txt).
//
// The word that holds the host's nought elsewhere has two halves here: the lower one is the distance in quarters of a metre (0: as the title has it),
// the upper one is the nought. Only that half may be added to a row.
//
// Each plant has a distance of its own, by the numbers of its place, between a half of the word's and all of it. So the field thins out over the second
// half of the way and there is no edge that walks with the camera. Over the last tenth of its own way a plant goes in the title's own noise: what is
// left of it is multiplied into the fade the title hands to the pixel program.
#define XIAOHU_NEAR_ZERO(word) ((word) >> 16u)
#define XIAOHU_NEAR_FAR(word) ((word) & 65535u)

/// What is left of a plant `away` metres from the camera: 1 all of it, 0 nothing. `plant`: its words, the first six bytes of which are its place.
float left_of(uint4 plant, float away, uint quarters)
{
    uint h = (plant.x * 2654435761u) ^ ((plant.y & 65535u) * 40503u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    const float own = 0.25 * (float)quarters * mad(7.62939453e-06, (float)(h >> 16u), 0.5);
    // (`quarters` is at least 1 here. A distance that is no number leaves the plant out: so would its corners be.)
    return saturate(10.0 - 10.0 * away / own);
}

#endif
