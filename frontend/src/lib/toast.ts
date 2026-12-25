// The toasts, for the modules that load them only when there is something to say (import('$lib/toast')). Loading the library
// itself that way made all of it an entry of the build, with parts that import each other in a circle.
export { toast } from 'svelte-sonner';
