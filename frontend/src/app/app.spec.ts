import { TestBed } from '@angular/core/testing';
import { App } from './app';

describe('App', () => {
  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [App],
    }).compileComponents();
  });

  it('should create the app', () => {
    const fixture = TestBed.createComponent(App);
    expect(fixture.componentInstance).toBeTruthy();
  });

  it('should render Material card with Ibaretama title', async () => {
    const fixture = TestBed.createComponent(App);
    await fixture.whenStable();
    const compiled = fixture.nativeElement as HTMLElement;

    expect(compiled.querySelector('mat-card')).toBeTruthy();
    expect(compiled.querySelector('h1')?.textContent).toContain('Ibaretama');
  });

  it('should toggle signal state when clicking Material button', async () => {
    const fixture = TestBed.createComponent(App);
    await fixture.whenStable();
    const compiled = fixture.nativeElement as HTMLElement;

    const status = () =>
      compiled.querySelector('[data-testid="poc-status"]')?.textContent?.trim();
    expect(status()).toBe('Pronto para verificação');

    const button = compiled.querySelector('button') as HTMLButtonElement;
    button.click();
    await fixture.whenStable();

    expect(status()).toBe('Verificação interativa concluída');
  });
});
