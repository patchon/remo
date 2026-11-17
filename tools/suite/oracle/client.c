/* tools/suite/oracle/client.c: FreeRDP's whole client as the second opinion on a replayed
 * session (docs/design/2026-11-17-the-test-suite.md, 4): it connects to the suite's replay
 * server, decodes in software into its GDI buffer with every channel in the main thread, and
 * writes its desktop when asked. Built and run in podman by tools/suite/replay.py; nothing of it
 * ships.
 *
 *   oracle-client OUTDIR /v:host:port /u:x /p:x /sec:tls /cert:ignore /size:WxH /gfx:AVC444
 *
 * Standard input, a line each: `dump NAME` writes OUTDIR/NAME-WIDTHxHEIGHT.bgrx (four bytes a
 * pixel, blue first, row after row) once nothing has come from the server for a while, and
 * answers `dumped NAME WIDTH HEIGHT` on standard output; `quit` ends. It says `connected`
 * once it is, and `ended` when the session is over.
 *
 * Two things it does that FreeRDP's own clients do not, both because the replay is a recording
 * made for a client that named the dynamic-channel static channel alone, and channel ids go by
 * the order the channels are named in:
 *
 * - It names that channel alone. FreeRDP's loader adds rdpdr, and rdpsnd with it, for a client
 *   that takes auto-detect requests or heartbeats ("these RDP8 features require rdpdr to be
 *   registered", client/common/cmdline.c), so those are off while the channels are chosen.
 * - It takes those requests all the same, which a recording of a Windows server is full of: they
 *   are on again before anything is sent.
 *
 * # Attribution
 *
 * Written after FreeRDP 3.33.1's sample client, client/Sample/tf_freerdp.c and tf_channels.c
 * (Copyright 2011 Marc-Andre Moreau, Copyright 2016,2018 Armin Novak, Copyright 2016,2018
 * Thincast Technologies GmbH; Apache License, Version 2.0, whose text is
 * tools/adapted-notices/'s): the entry points, the callbacks a client has to give, and the
 * loop over its event handles are that client's.
 */
#include <freerdp/freerdp.h>
#include <freerdp/client.h>
#include <freerdp/client/cmdline.h>
#include <freerdp/client/channels.h>
#include <freerdp/channels/channels.h>
#include <freerdp/gdi/gdi.h>
#include <freerdp/gdi/gfx.h>
#include <freerdp/primitives.h>
#include <winpr/synch.h>
#include <winpr/thread.h>

#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef struct
{
	rdpClientContext common;
} oracleContext;

static const char* out_dir = ".";
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static char pending[128]; /* the dump asked for, if any */
static int quit = 0;

static void* read_commands(void* arg)
{
	char line[256];
	(void)arg;
	while (fgets(line, sizeof(line), stdin))
	{
		char name[128];
		if (sscanf(line, "dump %127s", name) == 1)
		{
			pthread_mutex_lock(&lock);
			strcpy(pending, name);
			pthread_mutex_unlock(&lock);
		}
		else if (strncmp(line, "quit", 4) == 0)
			break;
	}
	quit = 1;
	return NULL;
}

static void channel_connected(void* context, const ChannelConnectedEventArgs* e)
{
	freerdp_client_OnChannelConnectedEventHandler(context, e);
}

static void channel_disconnected(void* context, const ChannelDisconnectedEventArgs* e)
{
	freerdp_client_OnChannelDisconnectedEventHandler(context, e);
}

static BOOL pre_connect(freerdp* instance)
{
	rdpSettings* s = instance->context->settings;
	/* Nothing that makes the client name a static channel besides drdynvc: the recording was made
	 * by a client that named that one alone, and channel ids go by position. */
	const FreeRDP_Settings_Keys_Bool off[] = { FreeRDP_AudioPlayback,
		                                       FreeRDP_AudioCapture,
		                                       FreeRDP_DeviceRedirection,
		                                       FreeRDP_RedirectClipboard,
		                                       FreeRDP_RedirectDrives,
		                                       FreeRDP_RedirectHomeDrive,
		                                       FreeRDP_RedirectPrinters,
		                                       FreeRDP_RedirectSmartCards,
		                                       FreeRDP_RedirectSerialPorts,
		                                       FreeRDP_EncomspVirtualChannel,
		                                       FreeRDP_RemdeskVirtualChannel,
		                                       FreeRDP_RemoteApplicationMode };
	const FreeRDP_Settings_Keys_Bool on[] = { FreeRDP_SupportGraphicsPipeline,
		                                      FreeRDP_SupportDynamicChannels,
		                                      FreeRDP_SupportDisplayControl,
		                                      FreeRDP_SynchronousStaticChannels,
		                                      FreeRDP_SynchronousDynamicChannels };
	for (size_t i = 0; i < ARRAYSIZE(off); i++)
		if (!freerdp_settings_set_bool(s, off[i], FALSE))
			return FALSE;
	for (size_t i = 0; i < ARRAYSIZE(on); i++)
		if (!freerdp_settings_set_bool(s, on[i], TRUE))
			return FALSE;
	if (PubSub_SubscribeChannelConnected(instance->context->pubSub, channel_connected) < 0)
		return FALSE;
	if (PubSub_SubscribeChannelDisconnected(instance->context->pubSub, channel_disconnected) < 0)
		return FALSE;
	return TRUE;
}

/* The features FreeRDP names rdpdr for, off while the channels are chosen (above). */
static const FreeRDP_Settings_Keys_Bool rdp8[] = { FreeRDP_NetworkAutoDetect,
	                                               FreeRDP_SupportHeartbeatPdu,
	                                               FreeRDP_SupportMultitransport };

static BOOL load_channels(freerdp* instance)
{
	rdpSettings* s = instance->context->settings;
	for (size_t i = 0; i < ARRAYSIZE(rdp8); i++)
		if (!freerdp_settings_set_bool(s, rdp8[i], FALSE))
			return FALSE;
	if (!freerdp_client_load_channels(instance))
		return FALSE;
	for (size_t i = 0; i < 2; i++)
		if (!freerdp_settings_set_bool(s, rdp8[i], TRUE))
			return FALSE;
	return TRUE;
}

static BOOL begin_paint(rdpContext* context)
{
	context->gdi->primary->hdc->hwnd->invalid->null = TRUE;
	return TRUE;
}

static BOOL end_paint(rdpContext* context)
{
	(void)context;
	return TRUE;
}

static BOOL desktop_resize(rdpContext* context)
{
	rdpSettings* s = context->settings;
	return gdi_resize(context->gdi, freerdp_settings_get_uint32(s, FreeRDP_DesktopWidth),
	                  freerdp_settings_get_uint32(s, FreeRDP_DesktopHeight));
}

static BOOL post_connect(freerdp* instance)
{
	if (!gdi_init(instance, PIXEL_FORMAT_BGRX32))
		return FALSE;
	instance->context->update->BeginPaint = begin_paint;
	instance->context->update->EndPaint = end_paint;
	instance->context->update->DesktopResize = desktop_resize;
	return TRUE;
}

static void post_disconnect(freerdp* instance)
{
	PubSub_UnsubscribeChannelConnected(instance->context->pubSub, channel_connected);
	PubSub_UnsubscribeChannelDisconnected(instance->context->pubSub, channel_disconnected);
	gdi_free(instance);
}

static void dump(rdpContext* context, const char* name)
{
	char path[512];
	rdpGdi* gdi = context->gdi;
	snprintf(path, sizeof(path), "%s/%s-%dx%d.bgrx", out_dir, name, (int)gdi->width,
	         (int)gdi->height);
	FILE* f = fopen(path, "wb");
	if (!f)
	{
		perror(path);
		return;
	}
	for (INT32 y = 0; y < gdi->height; y++)
		fwrite(gdi->primary_buffer + (size_t)y * gdi->stride, 4, (size_t)gdi->width, f);
	fclose(f);
	printf("dumped %s %d %d\n", name, (int)gdi->width, (int)gdi->height);
	fflush(stdout);
}

static BOOL client_new(freerdp* instance, rdpContext* context)
{
	(void)context;
	instance->PreConnect = pre_connect;
	instance->LoadChannels = load_channels;
	instance->PostConnect = post_connect;
	instance->PostDisconnect = post_disconnect;
	return TRUE;
}

static void client_free(freerdp* instance, rdpContext* context)
{
	(void)instance;
	(void)context;
}

static int client_start(rdpContext* context)
{
	(void)context;
	return 0;
}

int main(int argc, char* argv[])
{
	RDP_CLIENT_ENTRY_POINTS entry = { 0 };
	pthread_t reader;
	int rc = 1;
	if (argc < 3)
	{
		fprintf(stderr, "usage: oracle-client OUTDIR /v:host:port ...\n");
		return 2;
	}
	out_dir = argv[1];
	/* FreeRDP's portable arithmetic, which core's decoders are written to: its vector colour
	 * conversion rounds differently, by a level here and there (tools/gfx_oracle does the same). */
	primitives_set_hints(PRIMITIVES_PURE_SOFT);
	entry.Version = RDP_CLIENT_INTERFACE_VERSION;
	entry.Size = sizeof(RDP_CLIENT_ENTRY_POINTS_V1);
	entry.ContextSize = sizeof(oracleContext);
	entry.ClientNew = client_new;
	entry.ClientFree = client_free;
	entry.ClientStart = client_start;
	entry.ClientStop = client_start;
	rdpContext* context = freerdp_client_context_new(&entry);
	if (!context)
		return 1;
	argv[1] = argv[0];
	if (freerdp_client_settings_parse_command_line(context->settings, argc - 1, argv + 1, FALSE))
		goto out;
	if (freerdp_client_start(context) != 0)
		goto out;
	freerdp* instance = context->instance;
	if (!freerdp_connect(instance))
	{
		fprintf(stderr, "oracle-client: connection failed 0x%08x\n",
		        (unsigned)freerdp_get_last_error(context));
		goto out;
	}
	printf("connected\n");
	fflush(stdout);
	pthread_create(&reader, NULL, read_commands, NULL);
	int idle = 0;
	while (!quit && !freerdp_shall_disconnect_context(context))
	{
		HANDLE handles[MAXIMUM_WAIT_OBJECTS] = { 0 };
		DWORD count = freerdp_get_event_handles(context, handles, ARRAYSIZE(handles));
		if (count == 0)
			break;
		DWORD status = WaitForMultipleObjects(count, handles, FALSE, 50);
		if (status == WAIT_FAILED)
			break;
		if (status == WAIT_TIMEOUT)
		{
			/* Nothing from the server for a while: what it sent is all drawn. */
			if (++idle >= 3)
			{
				char name[128] = "";
				pthread_mutex_lock(&lock);
				strcpy(name, pending);
				pending[0] = 0;
				pthread_mutex_unlock(&lock);
				if (name[0])
					dump(context, name);
			}
			continue;
		}
		idle = 0;
		if (!freerdp_check_event_handles(context))
		{
			fprintf(stderr, "oracle-client: the session ended 0x%08x\n",
			        (unsigned)freerdp_get_last_error(context));
			break;
		}
	}
	rc = 0;
	printf("ended\n");
	fflush(stdout);
	freerdp_disconnect(instance);
out:
	freerdp_client_context_free(context);
	return rc;
}
