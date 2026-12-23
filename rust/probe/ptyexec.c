// Does the close of a terminal in one thread hold the output of a program that another thread starts at that moment?
// usage: ptyexec PTY START LOCKED SECONDS
//   PTY: none, empty (nothing unread), unread (output that nobody read)
//   START: fork (fork and exec, every descriptor above 2 marked close-on-exec), spawn (posix_spawn, CLOEXEC_DEFAULT)
//   LOCKED: 0, or 1: the terminal is opened and closed only while no program is being started
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <spawn.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <util.h>

extern char **environ;
static pthread_mutex_t starting = PTHREAD_MUTEX_INITIALIZER;
static atomic_int over;
static int unread_output, locked;
static double longest_close;
static int terminals;

static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

static void *terminal_thread(void *unused) {
  (void)unused;
  while (!over) {
    int own, side;
    if (locked) pthread_mutex_lock(&starting);
    int failed = openpty(&own, &side, NULL, NULL, NULL);
    fcntl(own, F_SETFD, FD_CLOEXEC);
    fcntl(side, F_SETFD, FD_CLOEXEC);
    if (locked) pthread_mutex_unlock(&starting);
    if (failed) { usleep(1000); continue; }
    if (unread_output) write(side, "asked: \r\n", 9);
    usleep(arc4random_uniform(4000));
    if (locked) pthread_mutex_lock(&starting);
    double before = now();
    close(side);
    close(own);
    double took = now() - before;
    if (locked) pthread_mutex_unlock(&starting);
    if (took > longest_close) longest_close = took;
    terminals++;
  }
  return NULL;
}

int main(int argc, char **argv) {
  if (argc != 5) return 2;
  int with_terminal = strcmp(argv[1], "none") != 0;
  unread_output = strcmp(argv[1], "unread") == 0;
  int by_spawn = strcmp(argv[2], "spawn") == 0;
  locked = atoi(argv[3]);
  double end = now() + atof(argv[4]) * 1e3;
  pthread_t thread;
  if (with_terminal) pthread_create(&thread, NULL, terminal_thread, NULL);
  int runs = 0, late = 0;
  double longest = 0, longest_start = 0;
  char *args[] = {"printf", "x", NULL};
  while (now() < end) {
    int out[2];
    pid_t pid;
    double before = now();
    pthread_mutex_lock(&starting);
    if (pipe(out)) return 3;
    fcntl(out[0], F_SETFD, FD_CLOEXEC);
    fcntl(out[1], F_SETFD, FD_CLOEXEC);
    if (by_spawn) {
      posix_spawnattr_t attr;
      posix_spawn_file_actions_t files;
      posix_spawnattr_init(&attr);
      posix_spawnattr_setflags(&attr, POSIX_SPAWN_CLOEXEC_DEFAULT);
      posix_spawn_file_actions_init(&files);
      posix_spawn_file_actions_adddup2(&files, out[1], 1);
      if (posix_spawn(&pid, "/usr/bin/printf", &files, &attr, args, environ)) return 4;
      posix_spawn_file_actions_destroy(&files);
      posix_spawnattr_destroy(&attr);
    } else {
      int said[2];
      if (pipe(said)) return 3;
      fcntl(said[0], F_SETFD, FD_CLOEXEC);
      fcntl(said[1], F_SETFD, FD_CLOEXEC);
      pid = fork();
      if (pid == 0) {
        dup2(out[1], 1);
        for (int fd = 3; fd < 256; fd++) fcntl(fd, F_SETFD, FD_CLOEXEC);
        execv("/usr/bin/printf", args);
        write(said[1], "e", 1);
        _exit(127);
      }
      close(said[1]);
      char c;
      while (read(said[0], &c, 1) < 0 && errno == EINTR) {}
      close(said[0]);
    }
    close(out[1]);
    pthread_mutex_unlock(&starting);
    double started = now() - before;
    if (started > longest_start) longest_start = started;
    int status;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
    double ended = now();
    char piece[64];
    while (read(out[0], piece, sizeof piece) > 0) {}
    double waited = now() - ended;
    close(out[0]);
    runs++;
    if (waited > 50) late++;
    if (waited > longest) longest = waited;
  }
  over = 1;
  if (with_terminal) pthread_join(thread, NULL);
  printf("terminal %-6s start %-5s locked %d: %5d runs, output open over 50 ms after the exit %4d, longest %6.1f ms, "
         "longest start %6.1f ms, %5d terminals, longest close %6.1f ms\n",
         argv[1], argv[2], locked, runs, late, longest, longest_start, terminals, longest_close);
  return 0;
}
