import { Component, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatCardModule } from '@angular/material/card';
import { RouterOutlet } from '@angular/router';

@Component({
  imports: [RouterOutlet, MatButtonModule, MatCardModule],
  selector: 'app-root',
  styleUrl: './app.scss',
  templateUrl: './app.html',
})
export class App {
  protected readonly title = signal('Ibaretama');
  protected readonly checked = signal(false);

  protected toggleStatus(): void {
    this.checked.update((value) => !value);
  }
}
