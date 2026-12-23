/* rail-layer: layered render membrane.
 * Mikal idea 2026-12-23: RAIL does half the rendering, .NET finishes rest.
 * Layer stack per window, bottom to top:
 *   1. RAIL surface pixels (guest client area). Here: synthetic labelled
 *      membrane pattern, exact checksum. Real form: MS-RDPEGFX
 *      MAP_SURFACE_TO_WINDOW surface tagged with windowId, RAIL orders
 *      position it, client compositor stacks locally.
 *   2. Host .NET/Mono chrome layer (frame/title/buttons). Here: own code
 *      standing in for Mono, labelled. Real form: host Mono draws chrome
 *      Linux-side; KDE/KWin compositor owns placement, client requests.
 *   3. Semantic text/control overlay: guest .NET agent sends control tree
 *      (text + rect), host renders placeholder bars at exact rects.
 *      Labelled: not font rendering.
 * Boundary exact: RAIL pixels already contain guest text, so overlay only
 * works where guest suppresses/redraws that region; semantic overlay
 * needs guest agent UI tree (UIA), unproven. Membrane only: no real RAIL
 * session, no FreeRDP, no KWin, no Mono frame. */
#include <stdio.h>
#include <string.h>
#include <stdint.h>

#define CW 320
#define CH 240
#define MAXWIN 8
#define MAXCTL 8
#define TITLE_H 24
#define BORDER 4

typedef struct { uint8_t r,g,b,a; } Px;
static Px canvas[CW*CH];
static const Px BG = {0,0,0,255};           /* black desktop */
static const Px CHROME = {0x6b,0x7c,0x3f,255}; /* Luna Olive frame */
static const Px TITLE  = {0x3a,0x6e,0xa5,255};
static const Px BUTTON = {0xc0,0x39,0x2b,255};
static const Px OVERLAY= {0xff,0xd5,0x4d,255}; /* semantic text bar */

typedef struct { int x,y,w,h; char text[32]; } Ctl; /* client coords */
typedef struct {
    int alive; uint32_t id; int gen;
    int x,y,w,h;          /* outer rect, compositor-granted placement */
    int z;
    int has_surface; int surface_gen;
    Ctl ctl[MAXCTL]; int nctl;
} Win;
static Win wins[MAXWIN];
static int counters_refused, counters_local, counters_rail, counters_dotnet;

static Win* find(uint32_t id){ for(int i=0;i<MAXWIN;i++) if(wins[i].alive&&wins[i].id==id) return &wins[i]; return NULL; }

/* guest client-area pattern (membrane synthetic, labelled) */
static Px surface_px(uint32_t id,int cx,int cy){
    Px p; p.r=(uint8_t)(0x20+((cx+id)&0x3f)); p.g=(uint8_t)(0x40+(cy&0x3f)); p.b=0x80; p.a=255; return p;
}
static uint32_t surface_checksum(Win*w){
    uint32_t s=2166136261u; int cw=w->w-2*BORDER, ch=w->h-TITLE_H-BORDER;
    for(int y=0;y<ch;y++)for(int x=0;x<cw;x++){ Px p=surface_px(w->id,x,y);
        s=(s^p.r)*16777619u; s=(s^p.g)*16777619u; s=(s^p.b)*16777619u; }
    return s;
}
static int client_w(Win*w){ return w->w-2*BORDER; }
static int client_h(Win*w){ return w->h-TITLE_H-BORDER; }

static int map_surface(uint32_t id,int gen){
    Win*w=find(id);
    if(!w){ /* tombstone: destroyed window, stale surface */
        for(int i=0;i<MAXWIN;i++) if(wins[i].id==id&&wins[i].gen!=gen){
            counters_refused++; printf("refused surface stale_after_destroy id=0x%x gen=%d current=%d\n",id,gen,wins[i].gen); return -1; }
        counters_refused++; printf("refused surface unknown_window id=0x%x\n",id); return -1; }
    if(gen!=w->gen){ counters_refused++; printf("refused surface stale id=0x%x gen=%d current=%d\n",id,gen,w->gen); return -1; }
    w->has_surface=1; w->surface_gen=gen;
    printf("surface mapped id=0x%x gen=%d checksum=0x%08x\n",id,gen,surface_checksum(w));
    return 0;
}
static int add_overlay(uint32_t id,int x,int y,int cw,int ch,const char*text){
    Win*w=find(id);
    if(!w||x<0||y<0||x+cw>client_w(w)||y+ch>client_h(w)){
        counters_refused++; printf("refused overlay outside_client id=0x%x rect=%d,%d,%d,%d\n",id,x,y,cw,ch); return -1; }
    Ctl*c=&w->ctl[w->nctl++]; c->x=x;c->y=y;c->w=cw;c->h=ch; snprintf(c->text,sizeof c->text,"%s",text);
    printf("overlay added id=0x%x text=%s rect=%d,%d,%d,%d\n",id,text,x,y,cw,ch);
    return 0;
}
/* KDE-style: compositor owns placement, client requests, grant may clamp */
static void place(Win*w,int rx,int ry,int rw,int rh){
    int gx=rx<0?0:rx, gy=ry<0?0:ry;
    int gw=rw>CW-gx?CW-gx:rw, gh=rh>CH-gy?CH-gy:rh;
    printf("placement id=0x%x request=%d,%d,%d,%d granted=%d,%d,%d,%d\n",w->id,rx,ry,rw,rh,gx,gy,gw,gh);
    w->x=gx;w->y=gy;w->w=gw;w->h=gh;
}
static void put(int x,int y,Px p){ if(x>=0&&x<CW&&y>=0&&y<CH) canvas[y*CW+x]=p; }
static void composite(void){
    for(int i=0;i<CW*CH;i++) canvas[i]=BG;
    /* z ascending: lower first */
    for(int z=0;z<MAXWIN;z++) for(int i=0;i<MAXWIN;i++){ Win*w=&wins[i];
        if(!w->alive||w->z!=z) continue;
        /* 1 bottom: RAIL surface (client area) */
        if(w->has_surface) for(int y=0;y<client_h(w);y++)for(int x=0;x<client_w(w);x++)
            put(w->x+BORDER+x, w->y+TITLE_H+y, surface_px(w->id,x,y));
        /* 2 middle: host chrome frame/title/buttons, corners cut transparent */
        for(int y=0;y<w->h;y++)for(int x=0;x<w->w;x++){
            int corner=(x<2||x>=w->w-2)&&(y<2||y>=w->h-2);
            if(corner) continue; /* transparency where chrome absent */
            if(y<TITLE_H) put(w->x+x,w->y+y,TITLE);
            else if(x<BORDER||x>=w->w-BORDER||y>=w->h-BORDER) put(w->x+x,w->y+y,CHROME);
        }
        for(int y=4;y<20;y++)for(int x=w->w-24;x<w->w-8;x++) put(w->x+x,w->y+y,BUTTON);
        /* 3 top: semantic overlay bars exact rects */
        for(int c=0;c<w->nctl;c++){ Ctl*k=&w->ctl[c];
            for(int y=0;y<k->h;y++)for(int x=0;x<k->w;x++)
                put(w->x+BORDER+k->x+x, w->y+TITLE_H+k->y+y, OVERLAY); }
    }
}
static Px at(int x,int y){ return canvas[y*CW+x]; }
static int px_eq(Px a,Px b){ return a.r==b.r&&a.g==b.g&&a.b==b.b&&a.a==b.a; }

/* input routing by layer, topmost window first */
static const char* route_click(int x,int y){
    Win*best=NULL;
    for(int i=0;i<MAXWIN;i++){ Win*w=&wins[i];
        if(w->alive&&x>=w->x&&x<w->x+w->w&&y>=w->y&&y<w->y+w->h)
            if(!best||w->z>best->z) best=w; }
    if(!best) return "desktop";
    int lx=x-best->x, ly=y-best->y;
    int cx=lx-BORDER, cy=ly-TITLE_H;
    for(int c=0;c<best->nctl;c++){ Ctl*k=&best->ctl[c];
        if(cx>=k->x&&cx<k->x+k->w&&cy>=k->y&&cy<k->y+k->h){
            counters_dotnet++;
            printf("click %d,%d -> guest_dotnet control=%s id=0x%x\n",x,y,k->text,best->id);
            return "guest_dotnet"; } }
    if(ly<TITLE_H||lx<BORDER||lx>=best->w-BORDER||ly>=best->h-BORDER){
        counters_local++; printf("click %d,%d -> local_chrome id=0x%x\n",x,y,best->id); return "local_chrome"; }
    counters_rail++; printf("click %d,%d -> guest_rail id=0x%x client=%d,%d\n",x,y,best->id,cx,cy);
    return "guest_rail";
}

static int pass,fail;
#define CHECK(name,cond) do{ if(cond){pass++;printf("ok %s\n",name);}else{fail++;printf("FAIL %s\n",name);} }while(0)

int main(void){
    /* window A z=0, window B z=1 overlapping */
    Win*a=&wins[0]; a->alive=1;a->id=0x30024;a->gen=1;a->z=0; place(a,20,20,200,140);
    Win*b=&wins[1]; b->alive=1;b->id=0x30025;b->gen=1;b->z=1; place(b,150,90,140,110);
    CHECK("map_surface_a", map_surface(0x30024,1)==0);
    CHECK("map_surface_b", map_surface(0x30025,1)==0);
    CHECK("overlay_a", add_overlay(0x30024,10,10,80,12,"File")>=0);
    CHECK("overlay_outside_refused", add_overlay(0x30024,180,10,80,12,"Nope")<0);
    CHECK("surface_unknown_refused", map_surface(0x99999,1)<0);
    composite();
    /* pixel reads exact */
    CHECK("chrome_title_px", px_eq(at(30,30),TITLE));
    CHECK("chrome_frame_px", px_eq(at(21,100),CHROME));
    CHECK("button_px", px_eq(at(20+200-16,28),BUTTON));
    CHECK("client_px", px_eq(at(20+BORDER+100,20+TITLE_H+60), surface_px(0x30024,100,60)));
    CHECK("overlay_px", px_eq(at(20+BORDER+20,20+TITLE_H+15),OVERLAY));
    CHECK("corner_transparent_bg", px_eq(at(20,20),BG));
    /* z-order: overlap region shows B (top) title/client, not A */
    CHECK("zorder_top_title", px_eq(at(160,100),TITLE));
    CHECK("zorder_top_client", px_eq(at(150+BORDER+50,90+TITLE_H+50), surface_px(0x30025,50,50)));
    /* placement clamp: compositor owns */
    place(a,-50,-10,200,140);
    CHECK("placement_clamped", a->x==0&&a->y==0);
    place(a,20,20,200,140); composite();
    /* input routing by layer */
    CHECK("click_chrome_local", strcmp(route_click(30,30),"local_chrome")==0);
    CHECK("click_client_rail", strcmp(route_click(124,104),"guest_rail")==0);
    CHECK("click_overlay_dotnet", strcmp(route_click(54,59),"guest_dotnet")==0);
    CHECK("click_desktop", strcmp(route_click(310,230),"desktop")==0);
    /* destroy then stale surface refused */
    b->alive=0; b->gen++;
    CHECK("stale_surface_refused", map_surface(0x30025,1)<0);
    printf("counters local=%d rail=%d dotnet=%d refused=%d\n",
           counters_local,counters_rail,counters_dotnet,counters_refused);
    CHECK("counters_exact", counters_local==1&&counters_rail==1&&counters_dotnet==1&&counters_refused==3);
    printf("test_raillayer PASS=%d FAIL=%d\n",pass,fail);
    return fail?1:0;
}
