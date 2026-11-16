/* tools/gfx_oracle/oracle.c: FreeRDP's ClearCodec, Planar and Progressive decoders run over the
 * bitmap streams of a graphics capture, as a second opinion on core's
 * (docs/design/2026-11-16-a-picture-from-every-server.md).
 *
 *   gfx-oracle < commands > expected
 *
 * `commands` is what `cargo run -p remo-live --example gfx_oracle_input` writes from a capture:
 * records, each a line of text, the three that carry a bitmap stream followed by its bytes.
 *
 *   surface ID WIDTH HEIGHT          a surface was created
 *   delete-surface ID
 *   reset                            every surface is gone (ResetGraphics)
 *   frame ID                         a frame began
 *   clear SURFACE WIDTH HEIGHT LEN   a ClearCodec stream of LEN bytes follows
 *   planar SURFACE WIDTH HEIGHT LEN  a Planar stream
 *   progressive SURFACE LEN          a Progressive stream
 *
 * `expected` has a line for each stream, in order: its number counted from 0, its codec, and the
 * SHA-256 of what FreeRDP decoded it to, as blue, green and red bytes a pixel, the fourth byte
 * left out: for ClearCodec and Planar the stream's own WIDTH x HEIGHT rectangle, for Progressive
 * the whole of a surface that takes Progressive streams alone, so that a tile from an earlier
 * stream that a later one refines is in it. A stream FreeRDP refuses reads `refused` there.
 */
#include <freerdp/codec/clear.h>
#include <freerdp/codec/color.h>
#include <freerdp/codec/planar.h>
#include <freerdp/codec/progressive.h>
#include <freerdp/codec/region.h>
#include <freerdp/primitives.h>
#include <winpr/crypto.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_SURFACES 65536

typedef struct
{
	UINT32 width, height;
	BYTE* pixels; /* BGRX, width * height * 4, what Progressive alone has drawn */
} Surface;

static Surface surfaces[MAX_SURFACES];

static void die(const char* why)
{
	fprintf(stderr, "gfx-oracle: %s\n", why);
	exit(2);
}

/* The SHA-256 of `count` pixels of BGRX as BGR, in hex. */
static void say(unsigned long index, const char* codec, const BYTE* bgrx, size_t count)
{
	BYTE digest[WINPR_SHA256_DIGEST_LENGTH];
	BYTE* bgr = malloc(count * 3 + 1);
	if (!bgr)
		die("out of memory");
	for (size_t i = 0; i < count; i++)
		memcpy(bgr + i * 3, bgrx + i * 4, 3);
	if (!winpr_Digest(WINPR_MD_SHA256, bgr, count * 3, digest, sizeof(digest)))
		die("no SHA-256");
	free(bgr);
	printf("%lu %s ", index, codec);
	for (size_t i = 0; i < sizeof(digest); i++)
		printf("%02x", digest[i]);
	printf("\n");
}

static void drop_surface(PROGRESSIVE_CONTEXT* progressive, unsigned id)
{
	if (!surfaces[id].pixels)
		return;
	progressive_delete_surface_context(progressive, (UINT16)id);
	free(surfaces[id].pixels);
	surfaces[id].pixels = NULL;
}

int main(void)
{
	char line[256];
	unsigned long index = 0;
	UINT32 frame = 0;
	/* FreeRDP's portable arithmetic, not a fast path of this machine's processor: the colour
	 * conversion's vector forms round differently, and "what FreeRDP decodes it to" has to be one
	 * thing on every machine. */
	primitives_set_hints(PRIMITIVES_PURE_SOFT);
	CLEAR_CONTEXT* clear = clear_context_new(FALSE);
	PROGRESSIVE_CONTEXT* progressive = progressive_context_new(FALSE);
	if (!clear || !progressive)
		die("FreeRDP gave no codec context");

	while (fgets(line, sizeof(line), stdin))
	{
		unsigned id = 0, width = 0, height = 0;
		unsigned long len = 0;
		char codec[16] = "";

		if (sscanf(line, "surface %u %u %u", &id, &width, &height) == 3)
		{
			if (id >= MAX_SURFACES || width == 0 || height == 0 || width > 16384 || height > 16384)
				die("a surface out of range");
			drop_surface(progressive, id);
			surfaces[id].width = width;
			surfaces[id].height = height;
			surfaces[id].pixels = calloc((size_t)width * height, 4);
			if (!surfaces[id].pixels)
				die("out of memory");
			if (progressive_create_surface_context(progressive, (UINT16)id, width, height) < 0)
				die("FreeRDP made no Progressive context for a surface");
		}
		else if (sscanf(line, "delete-surface %u", &id) == 1)
		{
			if (id < MAX_SURFACES)
				drop_surface(progressive, id);
		}
		else if (strncmp(line, "reset", 5) == 0)
		{
			for (id = 0; id < MAX_SURFACES; id++)
				drop_surface(progressive, id);
		}
		else if (sscanf(line, "frame %u", &id) == 1)
		{
			frame = id;
		}
		else if (sscanf(line, "progressive %u %lu", &id, &len) == 2 ||
		         sscanf(line, "%15s %u %u %u %lu", codec, &id, &width, &height, &len) == 5)
		{
			BYTE* stream = malloc(len + 1);
			if (!stream || fread(stream, 1, len, stdin) != len)
				die("a stream shorter than its record says");
			if (codec[0] == '\0')
			{
				Surface* s = id < MAX_SURFACES ? &surfaces[id] : NULL;
				REGION16 invalid;
				region16_init(&invalid);
				if (!s || !s->pixels ||
				    progressive_decompress(progressive, stream, (UINT32)len, s->pixels,
				                           PIXEL_FORMAT_BGRX32, s->width * 4, 0, 0, &invalid,
				                           (UINT16)id, frame) < 0)
					printf("%lu progressive refused\n", index);
				else
					say(index, "progressive", s->pixels, (size_t)s->width * s->height);
				region16_uninit(&invalid);
			}
			else
			{
				BYTE* pixels = calloc((size_t)width * height + 1, 4);
				BOOL ok = FALSE;
				if (!pixels || width == 0 || height == 0)
					die("a rectangle of nothing");
				if (strcmp(codec, "clear") == 0)
				{
					ok = clear_decompress(clear, stream, (UINT32)len, width, height, pixels,
					                      PIXEL_FORMAT_BGRX32, width * 4, 0, 0, width, height,
					                      NULL) >= 0;
				}
				else if (strcmp(codec, "planar") == 0)
				{
					BITMAP_PLANAR_CONTEXT* planar =
					    freerdp_bitmap_planar_context_new(0, width, height);
					if (!planar)
						die("FreeRDP gave no Planar context");
					ok = planar_decompress(planar, stream, (UINT32)len, width, height, pixels,
					                       PIXEL_FORMAT_BGRX32, width * 4, 0, 0, width, height,
					                       FALSE);
					freerdp_bitmap_planar_context_free(planar);
				}
				else
					die("a record of a codec this does not know");
				if (ok)
					say(index, codec, pixels, (size_t)width * height);
				else
					printf("%lu %s refused\n", index, codec);
				free(pixels);
			}
			free(stream);
			index++;
		}
		else
			die("a line that is no record");
	}
	return 0;
}
