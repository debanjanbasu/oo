# AGENTS Documentation

## Dioxus

*Existing Dioxus content here...*

## Tailwind CSS 4

Tailwind CSS 4 is a utility-first CSS framework that provides styling options through predefined classes. Here are some best practices:

### Example 1: Basic Button
```html
<button class="bg-blue-500 text-white font-bold py-2 px-4 rounded">
  Button
</button>
```

### Example 2: Card Component
```html
<div class="max-w-sm rounded overflow-hidden shadow-lg">
  <img class="w-full" src="img/card.jpg" alt="Sunset in the mountains">
  <div class="px-6 py-4">
    <div class="font-bold text-xl mb-2">The Coldest Sunset</div>
    <p class="text-gray-700 text-base">
      In the coldest minute of the coldest sunset, magic happens.
    </p>
  </div>
  <div class="px-6 pt-4 pb-2">
    <span class="bg-blue-200 text-blue-800 text-xs font-bold mr-2 px-2.5 py-0.5 rounded">#tailwind</span>
  </div>
</div>
```

## DaisyUI

DaisyUI is a component library for Tailwind CSS. It extends Tailwind's utility classes with pre-built components, allowing for rapid development.

### Example 1: Alert Component
```html
<div class="alert alert-info">
  <div>
    <span>Info: You have new messages!</span>
  </div>
</div>
```

### Example 2: Button Component
```html
<button class="btn btn-primary">Click Me</button>
```

## Icon Integration

Integration of icons can greatly enhance the UI. Consider using Font Awesome or Heroicons. Here’s a guideline:

### Example 1: Font Awesome Integration
```html
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/font-awesome/6.0.0-beta3/css/all.min.css">

<i class="fas fa-camera-retro"></i>
```

### Example 2: Using Heroicons
```html
import { BellIcon } from '@heroicons/react/ solid'

<BellIcon className="h-6 w-6 text-blue-500" />
```

### Best Practices
- Use Tailwind CSS classes for styling instead of inline styles.
- Keep your components reusable.
- Optimize images for faster loading.
- Group utility classes wisely for maintainability.

---

These frameworks can speed up your development process, improve consistency, and ensure responsiveness in your designs.
