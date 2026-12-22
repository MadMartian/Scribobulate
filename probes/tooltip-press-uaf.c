/*
 * tooltip-press-uaf.c -- does GTK go on using a tooltip it has freed, after a mouse press
 * lands on that tooltip as it hides?
 *
 * Yes on GTK 4.6.9, X11. Rest the pointer on the button until its tooltip shows. Then, with
 * no pause between the two, move onto the tooltip and press; hold for a second; release:
 *     xdotool mousemove X Y mousedown 1; sleep 1; xdotool mouseup 1
 * It logs "g_object_ref: assertion 'G_IS_OBJECT (object)' failed". G_DEBUG=fatal-criticals
 * stops it there for a debugger. Run it on a private display, never a desktop in use.
 *
 * GtkPointerFocus keeps the pressed widget as a bare pointer, dropped only when the widget
 * unmaps, and the tooltip has unmapped already. src/platform/tooltipinput.rs is the
 * application's workaround.
 *
 * With a drag instead of a hold (move at 0.2 s and 0.7 s, release at 1 s), 4.8.3, 4.14.5 and
 * 4.20.4 die with SIGSEGV; 4.22.5 and 4.24.0 show nothing in 8 tries each.
 *
 * Build: cc tooltip-press-uaf.c -o tooltip-press-uaf $(pkg-config --cflags --libs gtk4)
 */
#include <gtk/gtk.h>
static void clicked (GtkGestureClick *g, int n, double x, double y, gpointer d) { g_print ("press %s %.0f %.0f\n", (char*)d, x, y); }
static void activate (GtkApplication *app, gpointer d) {
  GtkWidget *w = gtk_application_window_new (app);
  gtk_window_set_title (GTK_WINDOW (w), "minimal");
  gtk_window_set_default_size (GTK_WINDOW (w), 600, 400);
  GtkWidget *box = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  GtkWidget *b = gtk_button_new_with_label ("Button");
  gtk_widget_set_tooltip_text (b, "A tooltip with some words in it");
  gtk_widget_set_halign (b, GTK_ALIGN_START);
  GtkWidget *t = gtk_text_view_new ();
  gtk_text_buffer_set_text (gtk_text_view_get_buffer (GTK_TEXT_VIEW (t)), "one\ntwo\nthree\nfour", -1);
  gtk_widget_set_vexpand (t, TRUE);
  GtkGesture *g = gtk_gesture_click_new ();
  gtk_event_controller_set_propagation_phase (GTK_EVENT_CONTROLLER (g), GTK_PHASE_CAPTURE);
  g_signal_connect (g, "pressed", G_CALLBACK (clicked), "window");
  gtk_widget_add_controller (w, GTK_EVENT_CONTROLLER (g));
  gtk_box_append (GTK_BOX (box), b); gtk_box_append (GTK_BOX (box), t);
  gtk_window_set_child (GTK_WINDOW (w), box);
  gtk_window_present (GTK_WINDOW (w));
}
int main (int c, char **v) {
  setvbuf (stdout, NULL, _IONBF, 0);
  GtkApplication *a = gtk_application_new ("org.example.tip", G_APPLICATION_NON_UNIQUE);
  g_signal_connect (a, "activate", G_CALLBACK (activate), NULL);
  return g_application_run (G_APPLICATION (a), c, v);
}
